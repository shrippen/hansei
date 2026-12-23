package service

import (
	"context"
	"errors"
	"fmt"
	"path"
	"slices"
	"strings"
	"sync"
	"time"

	"git.arianw.de/shrippen/hansei/core/andon"
	"git.arianw.de/shrippen/hansei/core/batch"
	"git.arianw.de/shrippen/hansei/core/config"
	"git.arianw.de/shrippen/hansei/core/i18n"
	"git.arianw.de/shrippen/hansei/core/llm"
	"git.arianw.de/shrippen/hansei/core/redact"
	"git.arianw.de/shrippen/hansei/core/rules"
	"git.arianw.de/shrippen/hansei/core/secrets"
)

const (
	andonKeep  = 10 * time.Minute
	oneLineMax = 300 // characters of a text from Andon in a row
)

// andonDocs is what Andon answered last. A failed or incomplete answer keeps the findings
// known before: only a complete one says that something is fixed.
type andonDocs struct {
	mu       sync.Mutex
	findings []andon.Finding
	view     AndonView
	fetching bool

	sendError string // the last state did not reach Andon
}

func (s *Service) andonURL() string {
	s.cfgMu.Lock()
	defer s.cfgMu.Unlock()
	return s.cfg.Andon.URL
}

// andonFindings returns the findings that concern the allowed folders. refresh asks Andon
// now; otherwise an old answer is renewed in the background, so no page waits for the network.
func (s *Service) andonFindings(refresh bool) ([]andon.Finding, *AndonView) {
	if s.andonURL() == "" {
		return nil, nil
	}
	if refresh {
		s.fetchAndon()
	} else {
		s.renewAndon()
	}

	s.docs.mu.Lock()
	defer s.docs.mu.Unlock()
	var out []andon.Finding
	for _, f := range s.docs.findings {
		if s.concerns(f) {
			out = append(out, f)
		}
	}
	view := s.docs.view
	return out, &view
}

// concerns drops unknown rules and notes Hansei may not see or that are gone meanwhile.
func (s *Service) concerns(f andon.Finding) bool {
	if !slices.Contains(andon.Rules, f.Rule) {
		return false
	}
	if f.Path == "" {
		return true
	}
	_, ok := s.vault.Content(f.Path)
	return ok && s.vault.Allowed(f.Path)
}

// renewAndon asks Andon in the background when the last answer is old.
func (s *Service) renewAndon() {
	s.docs.mu.Lock()
	defer s.docs.mu.Unlock()
	if s.docs.fetching || s.opts.Now().Sub(s.docs.view.Checked) < andonKeep || s.ctx.Err() != nil {
		return
	}
	s.docs.fetching = true
	s.wg.Add(1)
	go func() {
		defer s.wg.Done()
		s.fetchAndon()
		s.docs.mu.Lock()
		s.docs.fetching = false
		s.docs.mu.Unlock()
		s.publish(Event{Kind: EventVault}) // the front ends load the findings again
	}()
}

func (s *Service) fetchAndon() {
	token, err := secrets.Get(config.AndonKey)
	var docs andon.Docs
	if err == nil {
		docs, err = andon.Fetch(s.ctx, s.andonURL(), token)
	}

	s.docs.mu.Lock()
	defer s.docs.mu.Unlock()
	s.docs.view = AndonView{Complete: err == nil && docs.Complete, Error: s.andonError(err), Checked: s.opts.Now()}
	if err != nil {
		return
	}
	if !docs.Complete {
		known := map[string]bool{}
		for _, f := range docs.Findings {
			known[f.ID] = true
		}
		for _, f := range s.docs.findings {
			if !known[f.ID] {
				docs.Findings = append(docs.Findings, f)
			}
		}
	}
	s.docs.findings = docs.Findings
}

func (s *Service) andonError(err error) string {
	switch {
	case err == nil || errors.Is(err, context.Canceled):
		return ""
	case errors.Is(err, secrets.ErrNone):
		return i18n.T(s.lang, "andonNoKey")
	case errors.Is(err, andon.ErrKey):
		return i18n.T(s.lang, "andonBadKey")
	}
	return i18n.T(s.lang, "andonDown", err)
}

// addAndon puts Andon's findings beside those of the checks. They do not count for the
// conformity: that is the share of notes that follow the rulebook.
func (s *Service) addAndon(fv *FindingsView, refresh bool) {
	docs, view := s.andonFindings(refresh)
	fv.Andon = view
	if view != nil && view.Error == "" {
		s.docs.mu.Lock()
		view.Error = s.docs.sendError
		s.docs.mu.Unlock()
	}
	fv.Findings, fv.Summary = slices.Clip(fv.Findings), slices.Clip(fv.Summary) // the report is shared: append copies
	sums := map[string]*rules.Summary{}
	for _, f := range docs {
		row := rules.Finding{Rule: rules.ID(f.Rule), Path: f.Path, Detail: oneLine(andonDetail(f)), Excerpt: oneLine(andonExcerpt(f)), ID: f.ID}
		if strings.HasPrefix(f.Compose, "https://") || strings.HasPrefix(f.Compose, "http://") {
			row.Link = f.Compose
		}
		fv.Findings = append(fv.Findings, row)

		sum := sums[f.Rule]
		if sum == nil {
			sum = &rules.Summary{Rule: rules.ID(f.Rule), Paths: []string{}}
			sums[f.Rule] = sum
		}
		sum.Count++
		if f.Path != "" && !slices.Contains(sum.Paths, f.Path) {
			sum.Paths = append(sum.Paths, f.Path)
		}
	}
	for _, r := range andon.Rules {
		if sums[r] != nil {
			fv.Summary = append(fv.Summary, *sums[r])
		}
	}
}

// andonDetail names what the finding is about, e.g. "regis/kometa".
func andonDetail(f andon.Finding) string {
	switch f.Rule {
	case andon.Orphan:
		return f.Link
	case andon.Drift:
		var list []string
		for _, c := range f.Changes {
			list = append(list, fmt.Sprintf("%s: %s → %s (%s)", c.Field, c.Old, c.New, c.From))
		}
		return strings.Join(list, ", ")
	}
	return f.Host + "/" + f.Stack
}

// andonExcerpt lists the services of the stack, e.g. "kometa (kometateam/kometa:latest)".
func andonExcerpt(f andon.Finding) string {
	var list []string
	for _, c := range f.Services {
		text := c.Name
		if in := strings.Join(nonEmpty(c.Image, strings.Join(c.Ports, " ")), ", "); in != "" {
			text += " (" + in + ")"
		}
		list = append(list, text)
	}
	return strings.Join(list, "; ")
}

func nonEmpty(list ...string) []string {
	return slices.DeleteFunc(list, func(x string) bool { return x == "" })
}

// flat keeps a text from outside on one line, without secrets.
func flat(text string) string { return strings.Join(strings.Fields(redact.Mask(text)), " ") }

// oneLine is flat and short, for a row. A prompt gets the whole text: half a value is wrong.
func oneLine(text string) string {
	r := []rune(flat(text))
	if len(r) > oneLineMax {
		return string(r[:oneLineMax]) + "…"
	}
	return string(r)
}

// fromAndon lets the AI work on Andon's findings of one rule, at most as many as a batch
// has files. The batch claims them, so the next one takes the rest.
func (s *Service) fromAndon(rule, provider string) (BatchSummary, error) {
	task := i18n.T(s.lang, "andonTask."+rule)
	if task == "andonTask."+rule {
		return BatchSummary{}, errors.New(i18n.T(s.lang, "andonNoTask"))
	}
	prov, err := s.provider(provider)
	if err != nil {
		return BatchSummary{}, err
	}
	found, withheld, view := s.unclaimed(rule, prov)
	if len(found) == 0 && view != nil && view.Error != "" {
		return BatchSummary{}, errors.New(view.Error)
	}
	if len(found) == 0 && withheld > 0 {
		return BatchSummary{}, errors.New(i18n.T(s.lang, "localOnlyFindings"))
	}
	if len(found) == 0 {
		return BatchSummary{}, fmt.Errorf("no findings for %s", rule)
	}

	pattern, template, err := s.andonPattern(rule, prov)
	if err != nil {
		return BatchSummary{}, err
	}

	var list strings.Builder
	var claims, scope []string
	sources := nonEmpty(template)
	for _, f := range found {
		claims = append(claims, f.ID)
		sources = append(sources, nonEmpty(f.Path)...)
		fmt.Fprintf(&list, "- %s\n", flat(strings.Join(nonEmpty(f.Path, andonDetail(f), f.Compose, andonExcerpt(f)), " | ")))
		if dir := path.Dir(f.Path); f.Path != "" && !slices.Contains(scope, dir) {
			scope = append(scope, dir)
		}
	}
	slices.Sort(scope)
	return s.task(TaskInput{Instruction: task + "\n" + list.String() + pattern, Scope: scope, Provider: provider},
		batch.Batch{Source: batch.SourceAI, Rule: rule, Topic: i18n.T(s.lang, "rule."+rule), Claims: claims, Sources: sources})
}

// andonPattern says what a new note looks like: the template from the settings or, without
// one, a note that exists. Only services without a note need it. Also returns the template's path.
func (s *Service) andonPattern(rule string, prov llm.Provider) (string, string, error) {
	if rule != andon.Missing {
		return "", "", nil
	}
	s.cfgMu.Lock()
	tpl := s.cfg.Andon.Template
	s.cfgMu.Unlock()
	if tpl == "" {
		return "\n" + i18n.T(s.lang, "andonNoTemplate"), "", nil
	}

	text, exists, err := s.vault.Read(tpl)
	if err != nil || !exists {
		return "", "", errors.New(i18n.T(s.lang, "andonTemplateGone", tpl))
	}
	if s.vault.LocalOnly(tpl) && !prov.Local() {
		return "", "", errors.New(i18n.T(s.lang, "andonTemplateLocal", tpl))
	}
	return "\n" + i18n.T(s.lang, "andonTemplate", tpl, text), tpl, nil
}

// unclaimed returns Andon's findings of a rule that no open batch works on. Notes for local
// models only stay out of a task for another one and are counted: the finding quotes their frontmatter.
// What an earlier batch had comes last, the oldest first, so each finding gets its turn.
func (s *Service) unclaimed(rule string, prov llm.Provider) ([]andon.Finding, int, *AndonView) {
	s.store.Lock()
	taken, past := s.store.Claims()
	s.store.Unlock()
	s.rescan(true) // the findings are checked against the notes
	docs, view := s.andonFindings(true)
	var out []andon.Finding
	withheld := 0
	for _, f := range docs {
		if f.Rule != rule || slices.Contains(taken, f.ID) {
			continue
		}
		if f.Path != "" && s.vault.LocalOnly(f.Path) && !prov.Local() {
			withheld++
			continue
		}
		out = append(out, f)
	}
	slices.SortStableFunc(out, func(a, b andon.Finding) int { return past[a.ID].Compare(past[b.ID]) })
	return out[:min(len(out), s.cfg.MaxBatchFiles)], withheld, view
}
