package service

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"path"
	"slices"
	"strings"
	"unicode"

	"git.arianw.de/shrippen/hansei/core/agent"
	"git.arianw.de/shrippen/hansei/core/batch"
	"git.arianw.de/shrippen/hansei/core/config"
	"git.arianw.de/shrippen/hansei/core/diff"
	"git.arianw.de/shrippen/hansei/core/i18n"
	"git.arianw.de/shrippen/hansei/core/llm"
	"git.arianw.de/shrippen/hansei/core/rules"
	"git.arianw.de/shrippen/hansei/core/vault"
)

const (
	charsPerToken     = 4
	promptOverhead    = 2500 // system prompt, tool definitions
	repeatThreshold   = 3    // similar feedback this often → rule suggestion
	similarity        = 0.5
	minWordLen        = 4
	progressTextLimit = 140
	perMillion        = 1_000_000
)

// Task starts an AI run that builds a new batch. It returns at once; progress arrives as events.
func (s *Service) Task(in TaskInput) (BatchSummary, error) {
	return s.task(in, batch.Batch{Source: batch.SourceAI, Sources: []string{}})
}

// task is Task for a batch with a known origin: b brings the source and, if known, title,
// topic and rule. They are part of the first save.
func (s *Service) task(in TaskInput, origin batch.Batch) (BatchSummary, error) {
	instruction := strings.TrimSpace(in.Instruction)
	if instruction == "" {
		return BatchSummary{}, errors.New("empty task")
	}
	scope, err := s.cleanScope(in.Scope)
	if err != nil {
		return BatchSummary{}, err
	}
	prov, err := s.provider(in.Provider)
	if err != nil {
		return BatchSummary{}, err
	}
	if err := s.withinLimit(prov); err != nil {
		return BatchSummary{}, err
	}

	now := s.opts.Now()
	b := &origin
	b.ID, b.Instruction, b.Scope, b.Provider = batch.NewID(), instruction, scope, prov.Name()
	b.Status, b.Created, b.Updated = batch.StatusWorking, now, now
	if b.Title == "" {
		b.Title = shortTitle(instruction)
	}
	s.store.Lock()
	err = s.store.Put(b)
	sum := s.summary(b)
	s.store.Unlock()
	if err != nil {
		return BatchSummary{}, err
	}
	s.publish(Event{Kind: EventBatch, Batch: b.ID})

	findOnly := in.FindOnly
	s.start(b.ID, func(ctx context.Context) {
		var out agent.Outcome
		var err error
		if findOnly {
			out, err = agent.Find(ctx, s.env(prov, b.ID), instruction, scope)
		} else {
			out, err = agent.Create(ctx, s.env(prov, b.ID), instruction, scope)
		}
		s.finishCreate(b.ID, prov, out, stopReason(ctx, err))
	})
	return sum, nil
}

// cleanScope keeps allowed folders only; an empty scope means all allowed folders.
func (s *Service) cleanScope(scope []string) ([]string, error) {
	var out []string
	for _, f := range scope {
		f = strings.Trim(path.Clean("/"+strings.TrimSpace(f)), "/")
		if f == "" {
			continue
		}
		ok := false
		for _, a := range s.cfg.Allow {
			if config.Within(f, a) {
				ok = true
			}
		}
		for _, bl := range s.cfg.Block {
			if config.Within(f, bl) {
				ok = false
			}
		}
		if !ok {
			return nil, fmt.Errorf("%s is not an allowed folder", f)
		}
		out = append(out, f)
	}
	return out, nil
}

// env builds the agent environment; AI events become progress events of the batch.
// The run gets its own copy of the config, so a settings change cannot pull it away mid-run.
func (s *Service) env(prov llm.Provider, id string) agent.Env {
	s.cfgMu.Lock()
	cfg := *s.cfg
	s.cfgMu.Unlock()
	return agent.Env{Vault: s.vault, Config: &cfg, Provider: prov, Lang: s.lang, Now: s.opts.Now(),
		OnEvent: func(e llm.Event) { s.progress(id, prov, e) }}
}

func (s *Service) progress(id string, prov llm.Provider, e llm.Event) {
	switch e.Kind {
	case llm.EventUsage:
		// Live cost: what the batch used before plus this run so far.
		s.store.Lock()
		var live batch.Usage
		if b, err := s.store.Get(id); err == nil {
			live = b.Usage
		}
		s.store.Unlock()
		live.In += e.Usage.In
		live.Out += e.Usage.Out
		live.Cost += s.watchCost(id, prov, e.Usage)
		raw, _ := json.Marshal(live)
		s.publish(Event{Kind: EventUsage, Batch: id, Text: string(raw)})
	case llm.EventTool:
		text := e.Tool
		if e.Input != "" {
			text += " " + e.Input
		}
		if r := []rune(text); len(r) > progressTextLimit {
			text = string(r[:progressTextLimit]) + "…"
		}
		s.store.Lock()
		if b, err := s.store.Get(id); err == nil {
			b.Progress = text
		}
		s.store.Unlock()
		s.publish(Event{Kind: EventProgress, Batch: id, Text: text})
	case llm.EventText:
		s.publish(Event{Kind: EventAI, Batch: id, Text: e.Text})
	}
}

// start runs fn in the background and tracks it for Close and Cancel.
func (s *Service) start(id string, fn func(ctx context.Context)) {
	ctx, cancel := context.WithCancelCause(context.Background())
	s.runMu.Lock()
	s.running[id] = cancel
	s.runMu.Unlock()
	s.wg.Add(1)
	go func() {
		defer s.wg.Done()
		defer func() {
			s.runMu.Lock()
			delete(s.running, id)
			s.runMu.Unlock()
			cancel(nil)
			s.publish(Event{Kind: EventBatch, Batch: id})
		}()
		fn(ctx)
	}()
}

// Cancel stops a running AI task of a batch.
func (s *Service) Cancel(id string) error { s.cancel(id, nil); return nil }

// cancel stops a run; cause is what the batch shows as its error, nil for a stop by hand.
func (s *Service) cancel(id string, cause error) {
	s.runMu.Lock()
	cancel, ok := s.running[id]
	s.runMu.Unlock()
	if ok {
		cancel(cause)
	}
}

// finishCreate stores the outcome of a create run.
func (s *Service) finishCreate(id string, prov llm.Provider, out agent.Outcome, runErr error) {
	cost := s.recordCost(id, prov, out.Usage) // also for a batch deleted meanwhile
	s.store.Lock()
	defer s.store.Unlock()
	b, err := s.store.Get(id)
	if err != nil {
		return
	}
	addUsage(b, out.Usage, cost)
	addSources(b, out.Sources)
	b.Progress = ""
	b.Updated = s.opts.Now()
	if out.Title != "" {
		b.Title = out.Title
	}
	b.Topic, b.Summary = out.Topic, out.Summary
	s.addProposals(b, out.Proposals, batch.AuthorAI, "")
	for _, f := range out.Found {
		b.Found = append(b.Found, batch.Found{Path: f.Path, Reason: f.Reason})
	}
	for _, q := range out.Questions {
		b.AddMessage(batch.Message{Role: batch.AuthorAI, Text: q, Question: true, Scope: batch.ScopeBatch})
	}

	switch {
	case runErr != nil && len(b.Files) == 0:
		b.Status, b.Error = batch.StatusFailed, i18n.T(s.lang, "failed", runErr.Error())
	case len(b.Files) == 0 && len(out.Questions) == 0 && len(b.Found) == 0:
		b.Status, b.Error = batch.StatusFailed, i18n.T(s.lang, "noProposal")
	default:
		b.Status = batch.StatusReview
		if runErr != nil {
			b.Error = i18n.T(s.lang, "failed", runErr.Error())
		}
	}
	s.raise(s.save(b))
	s.publish(Event{Kind: EventBatch, Batch: b.ID})
}

// addProposals turns proposals into files/versions of the batch. A proposal without line
// changes (e.g. only the final newline differs) adds nothing; if a revision drops every change
// of a file, the file is skipped, so it never blocks the batch. A written note opens again for
// what comes on top of it, e.g. your answer to a question; a rejected one stays rejected.
func (s *Service) addProposals(b *batch.Batch, props []agent.Proposal, author batch.Author, note string) {
	for _, p := range props {
		f, ok := b.File(p.Path)
		changed := diff.Compare(p.Base, p.Content).Changed()
		if ok && !changed && f.Status == batch.FileOpen {
			f.Status = s.settled(f)
			continue
		}
		if !changed {
			continue
		}
		if p.Exists {
			addSources(b, []string{p.Path})
		}
		if !ok {
			f = &batch.File{Path: p.Path, Base: p.Base, BaseHash: vault.Hash(p.Base), Exists: p.Exists, Status: batch.FileOpen, Decisions: map[string]batch.Decision{}}
			b.Files = append(b.Files, f)
		}
		if f.Status == batch.FileApplied {
			f.Base, f.BaseHash, f.Exists, f.Status = p.Base, vault.Hash(p.Base), p.Exists, batch.FileOpen
			f.Decisions, f.Reasons = map[string]batch.Decision{}, nil
		}
		if f.Status != batch.FileOpen {
			continue
		}
		f.Summary = p.Summary
		f.AddVersion(batch.Version{Content: p.Content, Author: author, Note: note, Changes: p.Changes, Created: s.opts.Now()})
	}
}

// addSources keeps whose text the batch holds or the AI got. A new slice: a running round holds a copy.
// Unknown sources stay unknown.
func addSources(b *batch.Batch, paths []string) {
	if b.Sources == nil {
		return
	}
	all := append(append([]string{}, b.Sources...), paths...)
	slices.Sort(all)
	b.Sources = slices.Compact(all)
}

func addUsage(b *batch.Batch, u llm.Usage, cost float64) {
	b.Usage.In += u.In
	b.Usage.Out += u.Out
	b.Usage.Cost += cost
}

// Feedback stores your message and lets the AI revise the batch.
func (s *Service) Feedback(in FeedbackInput) (batch.Message, error) {
	text := strings.TrimSpace(in.Text)
	if text == "" && in.Quick == "" {
		return batch.Message{}, errors.New("empty feedback")
	}
	s.store.Lock()
	b, err := s.store.Get(in.Batch)
	if err != nil {
		s.store.Unlock()
		return batch.Message{}, err
	}
	s.runMu.Lock()
	_, running := s.running[b.ID]
	s.runMu.Unlock()
	if running {
		s.store.Unlock()
		return batch.Message{}, ErrRunning
	}
	if err := s.barred(b); err != nil {
		s.store.Unlock()
		return batch.Message{}, err
	}
	scope := batch.Scope(in.Scope)
	if scope == "" {
		scope = batch.ScopeBatch
	}
	before := copyBatch(b)
	msg := b.AddMessage(batch.Message{Role: batch.AuthorUser, Text: text, Scope: scope, Path: in.Path, Hunk: in.Hunk,
		Quick: in.Quick, Remember: in.Remember, Created: s.opts.Now()})
	b.Revising = true
	if b.Status == batch.StatusDone || b.Status == batch.StatusFailed {
		b.Status = batch.StatusReview
	}
	s.suggestFromRepeats(b, msg)
	if err := s.save(b); err != nil {
		*b = *before // no run starts, so nothing may wait for one
		s.store.Unlock()
		return msg, err
	}
	snapshot := copyBatch(b)
	s.store.Unlock()
	s.publish(Event{Kind: EventBatch, Batch: b.ID})

	prov, err := s.provider(b.Provider)
	if err == nil {
		err = s.withinLimit(prov)
	}
	if err != nil {
		s.endRevision(b.ID, nil, agent.Outcome{}, err)
		return msg, err
	}
	s.start(b.ID, func(ctx context.Context) {
		out, err := agent.Revise(ctx, s.env(prov, b.ID), snapshot, msg)
		s.endRevision(b.ID, prov, out, stopReason(ctx, err))
	})

	if in.Remember {
		_, err := s.RuleBatch(b.ID, text)
		s.raise(err)
	}
	return msg, nil
}

// barred is the error for a batch that must not go to its provider (any more).
func (s *Service) barred(b *batch.Batch) error {
	prov, err := s.provider(b.Provider)
	if err != nil {
		return nil // nothing can be sent; the run reports it
	}
	note, barred := agent.Barred(s.env(prov, b.ID), b)
	if !barred {
		return nil
	}
	if note == "" {
		return errors.New(i18n.T(s.lang, "barredUnknown"))
	}
	return errors.New(i18n.T(s.lang, "barred", note))
}

// Regenerate asks for a new proposal for one hunk (or the whole file if hunk is empty).
func (s *Service) Regenerate(id, path, hunk string) (batch.Message, error) {
	scope := batch.ScopeFile
	if hunk != "" {
		scope = batch.ScopeHunk
	}
	return s.Feedback(FeedbackInput{Batch: id, Scope: string(scope), Path: path, Hunk: hunk, Text: i18n.T(s.lang, "regenerate")})
}

// endRevision stores the outcome of a revision run.
func (s *Service) endRevision(id string, prov llm.Provider, out agent.Outcome, runErr error) {
	cost := s.recordCost(id, prov, out.Usage) // also for a batch deleted meanwhile
	s.store.Lock()
	defer s.store.Unlock()
	b, err := s.store.Get(id)
	if err != nil {
		return
	}
	addUsage(b, out.Usage, cost)
	addSources(b, out.Sources)
	b.Revising, b.Progress, b.Error = false, "", ""
	b.Updated = s.opts.Now()
	before := versionCounts(b)
	s.addProposals(b, out.Proposals, batch.AuthorAI, "feedback")
	created := newVersions(b, before)
	for _, q := range out.Questions {
		b.AddMessage(batch.Message{Role: batch.AuthorAI, Text: q, Question: true, Scope: batch.ScopeBatch})
	}
	reply := out.Reply
	if runErr != nil {
		reply = i18n.T(s.lang, "failed", runErr.Error())
	}
	if reply == "" && len(out.Proposals) > 0 {
		reply = i18n.T(s.lang, "revisedReply")
	}
	if reply != "" {
		b.AddMessage(batch.Message{Role: batch.AuthorAI, Text: reply, Scope: batch.ScopeBatch, Versions: created})
	}
	if runErr == nil {
		b.AddMessage(batch.Message{Role: batch.AuthorSystem, Text: s.revisionSummary(b, created), Scope: batch.ScopeBatch, Versions: created})
	}
	if s.finished(b) {
		b.Status = batch.StatusDone
	}
	s.raise(s.save(b))
	s.publish(Event{Kind: EventBatch, Batch: b.ID})
}

// versionCounts remembers how many versions each file has before a revision.
func versionCounts(b *batch.Batch) map[string]int {
	out := map[string]int{}
	for _, f := range b.Files {
		out[f.Path] = len(f.Versions)
	}
	return out
}

// newVersions lists the files a revision gave a new version, e.g. {"IT/x.md": 3}.
func newVersions(b *batch.Batch, before map[string]int) map[string]int {
	out := map[string]int{}
	for _, f := range b.Files {
		if n := len(f.Versions); n > before[f.Path] {
			out[f.Path] = n
		}
	}
	return out
}

// revisionSummary says what a round changed: "v3 · Nextcloud.md: 2 Änderungen · Invoice Ninja.md unverändert".
func (s *Service) revisionSummary(b *batch.Batch, created map[string]int) string {
	if len(created) == 0 {
		return i18n.T(s.lang, "noNewVersion")
	}
	var parts []string
	for _, f := range b.Files {
		n, ok := created[f.Path]
		if !ok {
			parts = append(parts, i18n.T(s.lang, "unchangedFile", path.Base(f.Path)))
			continue
		}
		parts = append(parts, i18n.T(s.lang, "newVersion", n, path.Base(f.Path), len(f.Diff().Hunks)))
	}
	return strings.Join(parts, " · ")
}

// suggestFromRepeats adds a rule suggestion when you gave similar feedback several times.
func (s *Service) suggestFromRepeats(b *batch.Batch, msg batch.Message) {
	words := wordSet(msg.Text)
	if len(words) == 0 || msg.Remember {
		return
	}
	count := 0
	for _, other := range s.store.All() {
		for _, m := range other.Thread {
			if m.Role == batch.AuthorUser && m.ID != msg.ID && jaccard(words, wordSet(m.Text)) >= similarity {
				count++
			}
		}
	}
	if count+1 < repeatThreshold {
		return
	}
	for _, sg := range b.Suggestions {
		if jaccard(words, wordSet(sg.Text)) >= similarity {
			return
		}
	}
	b.Suggestions = append(b.Suggestions, batch.Suggestion{ID: batch.NewID(), Text: msg.Text, Count: count + 1,
		Status: batch.SuggestionOpen, Target: s.ruleFile(b.Scope)})
}

// Suggestion accepts (creates a rule batch) or dismisses a rule suggestion.
func (s *Service) Suggestion(id, sid string, accept bool) (BatchSummary, error) {
	s.store.Lock()
	b, err := s.store.Get(id)
	if err != nil {
		s.store.Unlock()
		return BatchSummary{}, err
	}
	var text string
	before := copyBatch(b)
	for i := range b.Suggestions {
		if b.Suggestions[i].ID != sid {
			continue
		}
		text = b.Suggestions[i].Text
		b.Suggestions[i].Status = batch.SuggestionDismissed
		if accept {
			b.Suggestions[i].Status = batch.SuggestionAccepted
		}
	}
	if text == "" {
		s.store.Unlock()
		return BatchSummary{}, errors.New("unknown suggestion")
	}
	if err = s.save(b); err != nil {
		*b = *before // still open: it can be tried again
	}
	s.store.Unlock()
	if err != nil {
		return BatchSummary{}, err
	}
	if !accept {
		s.publish(Event{Kind: EventBatch, Batch: id})
		return BatchSummary{}, nil
	}
	sum, err := s.RuleBatch(id, text)
	if err != nil {
		s.reopenSuggestion(id, sid)
	}
	return sum, err
}

// reopenSuggestion offers a rule again whose run did not start, e.g. at the monthly limit.
func (s *Service) reopenSuggestion(id, sid string) {
	s.store.Lock()
	defer s.store.Unlock()
	b, err := s.store.Get(id)
	if err != nil {
		return
	}
	for i := range b.Suggestions {
		if b.Suggestions[i].ID == sid {
			b.Suggestions[i].Status = batch.SuggestionOpen
		}
	}
	s.raise(s.save(b))
}

// RuleBatch lets the AI add a convention to the rulebook of the batch's folder, as its own batch.
func (s *Service) RuleBatch(fromBatch, text string) (BatchSummary, error) {
	s.store.Lock()
	b, err := s.store.Get(fromBatch)
	scope := []string(nil)
	provider := ""
	var sources []string
	if err == nil {
		err = s.barred(b)
	}
	if err == nil {
		sources = drawn(b)
		scope, provider = b.Scope, b.Provider
		if len(scope) == 0 && len(b.Files) > 0 {
			scope = []string{path.Dir(b.Files[0].Path)}
		}
	}
	s.store.Unlock()
	if err != nil {
		return BatchSummary{}, err
	}

	file := s.ruleFile(scope)
	if file == "" {
		return BatchSummary{}, errors.New(i18n.T(s.lang, "noRulebook"))
	}
	return s.task(TaskInput{Instruction: i18n.T(s.lang, "ruleTask", file, text), Scope: []string{path.Dir(file)}, Provider: provider},
		batch.Batch{Source: batch.SourceRule, Title: i18n.T(s.lang, "ruleTitle"), Topic: "Regeln", Sources: sources})
}

// drawn is what a rule from this batch may quote: all it read and its own notes, also those
// not written yet: they may be later. Unknown stays unknown.
func drawn(b *batch.Batch) []string {
	if b.Sources == nil {
		return nil
	}
	out := append([]string{}, b.Sources...)
	for _, f := range b.Files {
		out = append(out, f.Path)
	}
	return out
}

// ruleFile picks the first editable rulebook note for the folders.
func (s *Service) ruleFile(scope []string) string {
	folders := scope
	if len(folders) == 0 {
		folders = s.cfg.Allow
	}
	for _, f := range folders {
		for _, file := range s.cfg.RulebookFiles(f) {
			if s.vault.Allowed(file) {
				return file
			}
		}
	}
	return ""
}

// Estimate predicts the size of a task: the rulebook, the prompt and at most the notes in scope.
func (s *Service) Estimate(in TaskInput) (Estimate, error) {
	scope, err := s.cleanScope(in.Scope)
	if err != nil {
		return Estimate{}, err
	}
	prov, err := s.provider(in.Provider)
	if err != nil {
		return Estimate{}, err
	}
	book := rules.Rulebook(s.vault, s.cfg, scope, agent.ReaderOf(prov))
	chars := promptOverhead*charsPerToken + len(book.Text) + len(in.Instruction)
	est := Estimate{Local: prov.Local()}
	for _, n := range s.vault.Notes() {
		if !inFolders(n.Path, scope, s.cfg.Allow) {
			continue
		}
		if s.vault.LocalOnly(n.Path) && !prov.Local() {
			est.Blocked = append(est.Blocked, n.Path)
			continue
		}
		est.Notes++
		chars += n.Size
	}
	est.Tokens = chars / charsPerToken
	if pc, ok := s.cfg.ProviderByName(prov.Name()); ok && pc.PriceIn > 0 {
		est.HasPrice, est.Currency = true, pc.Currency
		est.Cost = float64(est.Tokens) * pc.PriceIn / perMillion
	}
	return est, nil
}

func inFolders(p string, scope, fallback []string) bool {
	if len(scope) == 0 {
		scope = fallback
	}
	for _, f := range scope {
		if config.Within(p, f) {
			return true
		}
	}
	return false
}

// copyBatch makes a snapshot for an AI run, so the run never races with your decisions.
func copyBatch(b *batch.Batch) *batch.Batch {
	c := *b
	c.Files = make([]*batch.File, len(b.Files))
	for i, f := range b.Files {
		fc := *f
		fc.Versions = append([]batch.Version(nil), f.Versions...)
		fc.Decisions = map[string]batch.Decision{}
		for k, v := range f.Decisions {
			fc.Decisions[k] = v
		}
		fc.Reasons = map[string]string{}
		for k, v := range f.Reasons {
			fc.Reasons[k] = v
		}
		c.Files[i] = &fc
	}
	c.Thread = append([]batch.Message(nil), b.Thread...)
	c.Suggestions = append([]batch.Suggestion(nil), b.Suggestions...)
	return &c
}

// shortTitle cuts a task to a provisional title until the AI names the batch.
func shortTitle(s string) string {
	s = strings.TrimSpace(strings.SplitN(s, "\n", 2)[0])
	if r := []rune(s); len(r) > 48 {
		return strings.TrimSpace(string(r[:48])) + "…"
	}
	return s
}

func wordSet(s string) map[string]bool {
	out := map[string]bool{}
	for _, w := range strings.FieldsFunc(strings.ToLower(s), func(r rune) bool { return !unicode.IsLetter(r) && !unicode.IsDigit(r) }) {
		if len([]rune(w)) >= minWordLen {
			out[w] = true
		}
	}
	return out
}

func jaccard(a, b map[string]bool) float64 {
	if len(a) == 0 || len(b) == 0 {
		return 0
	}
	inter := 0
	for w := range a {
		if b[w] {
			inter++
		}
	}
	return float64(inter) / float64(len(a)+len(b)-inter)
}
