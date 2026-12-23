package service

import (
	"errors"
	"fmt"
	"path"
	"slices"
	"sort"
	"strings"

	"git.arianw.de/shrippen/hansei/core/agent"
	"git.arianw.de/shrippen/hansei/core/andon"
	"git.arianw.de/shrippen/hansei/core/batch"
	"git.arianw.de/shrippen/hansei/core/i18n"
	"git.arianw.de/shrippen/hansei/core/rules"
)

// Findings runs the checks (cached for a few seconds).
func (s *Service) Findings(refresh bool) (FindingsView, error) { return s.findings(refresh), nil }

func (s *Service) findings(refresh bool) FindingsView {
	rep := s.checkNotes(refresh)
	fv := FindingsView{Report: rep, Titles: s.ruleTitles(), Open: map[string]string{}}
	if fv.Findings == nil {
		fv.Findings = []rules.Finding{}
	}
	if fv.Summary == nil {
		fv.Summary = []rules.Summary{}
	}
	s.addAndon(&fv, refresh)
	s.store.Lock()
	for _, b := range s.store.All() {
		if b.Rule != "" && b.Status != batch.StatusDone && b.Status != batch.StatusFailed {
			fv.Open[b.Rule] = b.ID
		}
	}
	s.store.Unlock()
	return fv
}

// checkNotes returns the findings of the own checks; the lists are shared, do not change them.
func (s *Service) checkNotes(refresh bool) rules.Report {
	s.rescan(refresh)
	s.repMu.Lock()
	defer s.repMu.Unlock()
	if s.report == nil || refresh || s.opts.Now().Sub(s.report.Checked) > findingsKeep {
		rep := rules.Check(s.vault, s.cfg, s.opts.Now())
		s.report = &rep
		s.reportHistory(s.stats.Conformity(s.opts.Now(), rep.Conformity))
		s.wakeAndon()
	}
	return *s.report
}

func (s *Service) ruleTitles() map[string]string {
	out := map[string]string{}
	for _, id := range rules.Order {
		out[string(id)] = i18n.T(s.lang, "rule."+string(id))
	}
	for _, id := range andon.Rules {
		out[id] = i18n.T(s.lang, "rule."+id)
	}
	return out
}

// FromFinding builds a batch for all findings of one rule: code names with a known
// replacement are fixed without AI, everything else goes to the AI.
func (s *Service) FromFinding(rule string, provider string) (BatchSummary, error) {
	if slices.Contains(andon.Rules, rule) {
		return s.fromAndon(rule, provider)
	}
	rep := s.checkNotes(true)
	var found []rules.Finding
	for _, f := range rep.Findings {
		if string(f.Rule) == rule {
			found = append(found, f)
		}
	}
	if len(found) == 0 {
		return BatchSummary{}, fmt.Errorf("no findings for %s", rule)
	}
	if rules.ID(rule) == rules.Codename {
		if sum, ok, err := s.codenameBatch(found); ok || err != nil {
			return sum, err
		}
	}

	prov, err := s.provider(provider)
	if err != nil {
		return BatchSummary{}, err
	}
	found = slices.DeleteFunc(found, func(f rules.Finding) bool { return s.vault.LocalOnly(f.Path) && !prov.Local() })
	if len(found) == 0 {
		return BatchSummary{}, errors.New(i18n.T(s.lang, "localOnlyFindings"))
	}

	paths := map[string]bool{}
	var list strings.Builder
	var sources []string
	for _, f := range found {
		sources = append(sources, f.Path)
		fmt.Fprintf(&list, "- %s:%d %s %s\n", f.Path, f.Line, f.Detail, f.Excerpt)
		paths[path.Dir(f.Path)] = true
	}
	var scope []string
	for p := range paths {
		scope = append(scope, p)
	}
	sort.Strings(scope)
	title := i18n.T(s.lang, "rule."+rule)
	return s.task(TaskInput{Instruction: i18n.T(s.lang, "findingTask", title, list.String()), Scope: scope, Provider: provider},
		batch.Batch{Source: batch.SourceAI, Rule: rule, Topic: title, Sources: slices.Compact(sources)})
}

// codenameBatch replaces code names that have a configured replacement. ok=false if none has one.
func (s *Service) codenameBatch(found []rules.Finding) (BatchSummary, bool, error) {
	byPath := map[string]bool{}
	for _, f := range found {
		byPath[f.Path] = true
	}
	now := s.opts.Now()
	b := &batch.Batch{ID: batch.NewID(), Title: i18n.T(s.lang, "codenameTitle"), Topic: i18n.T(s.lang, "rule.codename"),
		Source: batch.SourceRules, Rule: string(rules.Codename), Status: batch.StatusReview, Created: now, Updated: now,
		Summary: i18n.T(s.lang, "codenameSummary"), Sources: []string{}}

	paths := make([]string, 0, len(byPath))
	for p := range byPath {
		paths = append(paths, p)
	}
	sort.Strings(paths)
	for _, p := range paths {
		if len(b.Files) >= s.cfg.MaxBatchFiles {
			break
		}
		content, exists, err := s.vault.Read(p)
		if err != nil || !exists {
			continue
		}
		out, changes := s.replaceCodenames(content)
		if out == content {
			continue
		}
		s.addProposals(b, []agent.Proposal{{Path: p, Content: out, Base: content, Exists: true, Changes: changes}}, batch.AuthorRules, "")
	}
	if len(b.Files) == 0 {
		return BatchSummary{}, false, nil
	}
	s.store.Lock()
	defer s.store.Unlock()
	if err := s.store.Put(b); err != nil {
		return BatchSummary{}, true, err
	}
	s.publish(Event{Kind: EventBatch, Batch: b.ID})
	return s.summary(b), true, nil
}

func (s *Service) replaceCodenames(content string) (string, []batch.Change) {
	var changes []batch.Change
	olds := make([]string, 0, len(s.cfg.Checks.Codenames))
	for old := range s.cfg.Checks.Codenames {
		olds = append(olds, old)
	}
	sort.Strings(olds)
	for _, old := range olds {
		repl := s.cfg.Checks.Codenames[old]
		if repl == "" {
			continue
		}
		re := rules.WordRe(old)
		if !re.MatchString(content) {
			continue
		}
		content = rules.OutsideLinks(content, func(part string) string {
			return re.ReplaceAllString(part, "${1}"+strings.ReplaceAll(repl, "$", "$$")+"${2}")
		})
		changes = append(changes, batch.Change{Before: old, After: repl, Reason: i18n.T(s.lang, "codenameReason", old, repl), Rule: "codename"})
	}
	return content, changes
}
