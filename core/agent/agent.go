// Package agent turns a task or a piece of feedback into proposals, using an llm.Provider
// with tools that read the vault. It never writes to the vault and never touches batches;
// the service applies the Outcome.
//
//	task/feedback ─▶ prompt + rulebook ─▶ model ⇄ tools (list, search, read, backlinks)
//	                                          └─▶ propose_edit / ask_user / finish ─▶ Outcome
package agent

import (
	"context"
	"errors"
	"fmt"
	"slices"
	"strings"
	"time"

	"git.arianw.de/shrippen/hansei/core/batch"
	"git.arianw.de/shrippen/hansei/core/config"
	"git.arianw.de/shrippen/hansei/core/llm"
	"git.arianw.de/shrippen/hansei/core/redact"
	"git.arianw.de/shrippen/hansei/core/rules"
	"git.arianw.de/shrippen/hansei/core/vault"
)

// Env is what one run may use.
type Env struct {
	Vault    *vault.Vault
	Config   *config.Config
	Provider llm.Provider
	Lang     string // language for titles and replies, e.g. "de"
	Now      time.Time
	OnEvent  func(llm.Event)
}

// Proposal is the new full content of one note.
type Proposal struct {
	Path    string
	Content string
	Summary string
	Changes []batch.Change
	Base    string // vault content the model read
	Exists  bool
}

// Outcome is everything a run produced.
type Outcome struct {
	Title     string
	Topic     string
	Summary   string
	Reply     string
	Proposals []Proposal
	Questions []string
	Found     []Found
	Sources   []string // notes whose text the model got through a tool
	Usage     llm.Usage
}

// Found is a note a find-only run reports.
type Found struct {
	Path   string
	Reason string
}

var (
	// ErrNothing means the model finished without proposals or questions.
	ErrNothing = errors.New("agent: no proposals")
	// ErrNoProvider means the environment has no provider.
	ErrNoProvider = errors.New("agent: no AI provider configured")
)

// Create runs a new task: find the affected notes and propose edits.
func Create(ctx context.Context, env Env, instruction string, scope []string) (Outcome, error) {
	r := newRun(env, scope, nil)
	prompt := fmt.Sprintf(createPrompt, env.Now.Format(time.DateOnly), strings.Join(scopeNames(scope, env.Config), ", "),
		env.Config.MaxBatchFiles, langName(env.Lang), r.red.Redact(instruction))
	return r.run(ctx, prompt)
}

// Find lists the notes a task concerns without proposing any change ("Nur Befunde suchen").
func Find(ctx context.Context, env Env, instruction string, scope []string) (Outcome, error) {
	r := newRun(env, scope, nil)
	r.find = true
	prompt := fmt.Sprintf(findPrompt, env.Now.Format(time.DateOnly), strings.Join(scopeNames(scope, env.Config), ", "),
		langName(env.Lang), r.red.Redact(instruction))
	return r.run(ctx, prompt)
}

// Revise applies feedback to an existing batch.
func Revise(ctx context.Context, env Env, b *batch.Batch, feedback batch.Message) (Outcome, error) {
	r := newRun(env, b.Scope, b)
	if env.Provider == nil {
		return Outcome{}, ErrNoProvider
	}
	r.restricted = r.draws(b)
	var state strings.Builder
	for _, f := range b.Files {
		r.read[f.Path], r.exists[f.Path] = f.Base, f.Exists
		if r.withheld(f.Path) {
			fmt.Fprintf(&state, "<file path=%q status=%q>not for this model; leave it</file>\n", f.Path, f.Status)
			continue
		}
		tag, content := "proposed_content", f.Latest().Content
		if f.Status == batch.FileApplied {
			// Already in the vault: what comes now builds on the note as it is.
			current, exists, err := env.Vault.Read(f.Path)
			if err != nil {
				return Outcome{}, err
			}
			r.read[f.Path], r.exists[f.Path] = current, exists
			tag, content = "current_note", current
		}
		if r.restricted && f.Status != batch.FileApplied {
			fmt.Fprintf(&state, "<file path=%q status=%q>proposal withheld; read the note and propose anew what the task and the feedback ask</file>\n", f.Path, f.Status)
			continue
		}
		made := decisions(f)
		if r.restricted {
			made = withheldText + "\n"
		}
		fmt.Fprintf(&state, "<file path=%q status=%q>\n<%s>\n%s\n</%s>\n<decisions>\n%s</decisions>\n</file>\n",
			f.Path, f.Status, tag, r.red.Redact(content), tag, made)
	}
	instruction, thread := r.history(b)
	prompt := fmt.Sprintf(revisePrompt, env.Now.Format(time.DateOnly), langName(env.Lang), instruction,
		state.String(), thread, where(feedback), quick(feedback), r.red.Redact(Unquote(env, b, feedback.Text)))
	return r.run(ctx, prompt)
}

// withheldText stands where text would quote notes this provider must not get (any more).
const withheldText = "(withheld: may quote notes that are not for this model)"

// history is the task and the conversation so far. In a restricted batch both stay here,
// except a task you typed.
func (r *run) history(b *batch.Batch) (string, string) {
	instruction := r.red.Redact(b.Instruction)
	if r.restricted && (b.Rule != "" || b.Source == batch.SourceRule) { // built by Hansei, with quotes
		instruction = withheldText
	}
	if r.restricted {
		return instruction, withheldText
	}
	var thread strings.Builder
	for _, m := range b.Thread {
		fmt.Fprintf(&thread, "[%s%s] %s\n", m.Role, where(m), r.red.Redact(m.Text))
	}
	return instruction, thread.String()
}

// draws reports whether the batch drew on a note this provider must not get (any more), e.g.
// because its folder was blocked since. Then all the AI wrote may quote it. A batch that does
// not know its sources counts as such for a provider outside this machine.
func (r *run) draws(b *batch.Batch) bool {
	if b.Sources == nil && !r.env.Provider.Local() {
		return true
	}
	paths := slices.Clone(b.Sources) // plus the notes of the batch: each round sends them
	for _, f := range b.Files {
		paths = append(paths, f.Path)
	}
	return slices.ContainsFunc(paths, func(p string) bool {
		f, ok := b.File(p)
		unwritten := ok && !f.Exists && f.Status != batch.FileApplied // a new note, not written or taken back
		return r.withheld(p) || !unwritten && r.gone(p)
	})
}

// gone reports whether a note is no longer at its path: it may be in a blocked folder now.
func (r *run) gone(p string) bool {
	_, exists, err := r.env.Vault.Read(p)
	return err != nil || !exists
}

// Unquote is your text as this provider may get it: in a restricted batch without the AI's
// question, which may quote a note.
func Unquote(env Env, b *batch.Batch, text string) string {
	if !newRun(env, b.Scope, b).draws(b) {
		return text
	}
	return cutQuotes(b, text)
}

// Quotes reports whether your text holds something the AI wrote in this batch.
func Quotes(b *batch.Batch, text string) bool { return cutQuotes(b, text) != text }

// cutQuotes removes the question the app puts before your answer: „Question“: answer.
func cutQuotes(b *batch.Batch, text string) string {
	for _, m := range b.Thread {
		if m.Role != batch.AuthorAI {
			continue
		}
		// The app shows the question with secrets masked.
		for _, q := range []string{m.Text, redact.Mask(m.Text)} {
			first, _, _ := strings.Cut(q, "\n")
			text = strings.ReplaceAll(text, "„"+first+"“", withheldText)
		}
	}
	return text
}

// ReaderOf says which rule notes the provider may get.
func ReaderOf(p llm.Provider) rules.Reader {
	if p.Local() {
		return rules.LocalModel
	}
	return rules.ExternalModel
}

// run executes the model with the tools and collects the outcome.
func (r *run) run(ctx context.Context, prompt string) (Outcome, error) {
	if r.env.Provider == nil {
		return Outcome{}, ErrNoProvider
	}
	book := rules.Rulebook(r.env.Vault, r.env.Config, r.scope, ReaderOf(r.env.Provider))
	for _, f := range book.Files {
		r.source(f)
	}
	system := systemPrompt + "\n\n" + book.Text

	res, err := r.env.Provider.Run(ctx, llm.Request{
		System:   system,
		Prompt:   prompt,
		Tools:    r.tools(),
		MaxTurns: r.env.Config.MaxTurns,
		OnEvent:  r.env.OnEvent,
	})
	r.out.Usage = res.Usage
	if err != nil {
		return r.out, err
	}
	if r.out.Reply == "" {
		r.out.Reply = strings.TrimSpace(res.Text)
	}
	for _, p := range r.order {
		r.out.Proposals = append(r.out.Proposals, *r.props[p])
	}
	if len(r.out.Proposals) == 0 && len(r.out.Questions) == 0 && len(r.out.Found) == 0 && r.batch == nil {
		return r.out, ErrNothing
	}
	return r.out, nil
}

// decisions lists your decisions on the current version for the model.
func decisions(f *batch.File) string {
	var b strings.Builder
	for _, h := range f.Diff().Hunks {
		d := f.Decision(h.ID)
		if d == batch.Pending {
			continue
		}
		fmt.Fprintf(&b, "- %s: %q → %q", d, strings.Join(h.OldLines, "\n"), strings.Join(h.NewLines, "\n"))
		if reason := f.Reasons[h.ID]; reason != "" {
			fmt.Fprintf(&b, " (reason: %s)", reason)
		}
		b.WriteString("\n")
	}
	return redact.New().Redact(b.String())
}

func where(m batch.Message) string {
	switch m.Scope {
	case batch.ScopeFile:
		return " on file " + m.Path
	case batch.ScopeHunk:
		return fmt.Sprintf(" on a change in %s (hunk %s)", m.Path, m.Hunk)
	}
	return ""
}

func quick(m batch.Message) string {
	if m.Quick == "" {
		return ""
	}
	return "Quick reason: " + m.Quick + "\n"
}

func scopeNames(scope []string, c *config.Config) []string {
	if len(scope) == 0 {
		return c.Allow
	}
	return scope
}

func langName(lang string) string {
	if strings.HasPrefix(lang, "en") {
		return "English"
	}
	return "German"
}
