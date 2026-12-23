package service

import (
	"context"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"git.arianw.de/shrippen/hansei/core/andon"
	"git.arianw.de/shrippen/hansei/core/config"
	"git.arianw.de/shrippen/hansei/core/llm"
	"git.arianw.de/shrippen/hansei/core/rules"
	"git.arianw.de/shrippen/hansei/core/testvault"
)

const (
	quoted  = "Borg Backup Server" // the dead link in Nextcloud.md
	asked   = "Läuft Restic noch nach Borg?"
	dienste = "IT/Dienste"
)

// openCloud opens a service with an AI outside this machine that reads Nextcloud.md if it may
// and asks about it. sent collects all it was sent.
func openCloud(t *testing.T, localOnly ...string) (*Service, *[]string) {
	t.Helper()
	c := testvault.New(t)
	c.Providers = []config.Provider{{Name: "script", Kind: "script", Model: "script"}}
	c.Provider, c.LocalOnly = "script", localOnly
	sent := &[]string{}
	s, err := Open(c, Options{DataDir: t.TempDir(), Lang: "de", Providers: func(p config.Provider) (llm.Provider, error) {
		return cloud{llm.NewScript(p.Name, func(_ context.Context, req llm.Request, call llm.CallFunc) (string, error) {
			*sent = append(*sent, req.System+req.Prompt)
			if out, _ := call("read_note", map[string]string{"path": nextcloud}); strings.Contains(out, "# Nextcloud") {
				call("ask_user", map[string]string{"question": asked})
			}
			return "ok", nil
		})}, nil
	}})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(s.Close)
	return s, sent
}

// A task from findings quotes the notes: those for local models only stay out of it.
func TestFindingLocalOnly(t *testing.T) {
	s, sent := openCloud(t, dienste)
	b, err := s.FromFinding(string(rules.DeadLink), "")
	if err != nil {
		t.Fatal(err)
	}
	wait(t, s, b.ID)
	if got := (*sent)[0]; strings.Contains(got, quoted) || !strings.Contains(got, "Gibt es nicht") {
		t.Errorf("sent: %s", got)
	}

	if _, err := s.FromFinding(string(rules.Secret), ""); err == nil || !strings.Contains(err.Error(), "nur lokal bearbeitet") || len(*sent) != 1 {
		t.Errorf("only withheld findings: %v, %d runs", err, len(*sent))
	}
}

// Without a restriction the next round still gets the task and the conversation.
func TestFeedbackContext(t *testing.T) {
	s, sent := openCloud(t)
	b, err := s.FromFinding(string(rules.DeadLink), "")
	if err != nil {
		t.Fatal(err)
	}
	wait(t, s, b.ID)
	if _, err := s.Feedback(FeedbackInput{Batch: b.ID, Text: "Ja"}); err != nil {
		t.Fatal(err)
	}
	wait(t, s, b.ID)
	if got := (*sent)[1]; !strings.Contains(got, quoted) || !strings.Contains(got, asked) {
		t.Errorf("sent: %s", got)
	}
}

const (
	device     = "IT/Geräte/Nebelhorn.md"
	design     = "IT/Design.md"
	secretLine = "Restic nach Borg, sagt Nextcloud.md"
	own        = "Bitte die Backups prüfen"
	blockedDir = "Tagebuch"
)

// openAsking opens a service with an AI outside this machine. In its first round it reads the
// note, asks about it and proposes a new note with its text; later it proposes that note again.
func openAsking(t *testing.T, note string) (*Service, *[]string, string) {
	t.Helper()
	s, sent := openCloud(t)
	s.opts.Providers = func(p config.Provider) (llm.Provider, error) {
		return cloud{llm.NewScript(p.Name, func(_ context.Context, req llm.Request, call llm.CallFunc) (string, error) {
			out, _ := call("read_proposal", map[string]string{"path": newNote})
			*sent = append(*sent, req.System+req.Prompt+out)
			if len(*sent) > 1 {
				return "ok", nil
			}
			call("read_note", map[string]string{"path": note})
			call("propose_edit", map[string]any{"path": newNote, "content": secretLine + "\n", "summary": "neu"})
			call("ask_user", map[string]string{"question": asked})
			return "ok", nil
		})}, nil
	}
	b, err := s.Task(TaskInput{Instruction: own, Scope: []string{"IT/Geräte", "IT/Dienste/Regis", "IT/Dienste/Nebelhorn"}})
	if err != nil {
		t.Fatal(err)
	}
	wait(t, s, b.ID)
	return s, sent, b.ID
}

// moveAway moves a note into the blocked folder, as you would in Obsidian.
func moveAway(t *testing.T, s *Service, note string) {
	t.Helper()
	root := s.cfg.Vault
	if err := os.Rename(filepath.Join(root, note), filepath.Join(root, blockedDir, filepath.Base(note))); err != nil {
		t.Fatal(err)
	}
}

func patched(t *testing.T, s *Service, patch SettingsPatch) {
	t.Helper()
	if _, err := s.SetSettings(patch); err != nil {
		t.Fatal(err)
	}
}

// refuses checks that a batch takes no feedback, no request for a new proposal and no rule,
// that nothing of it leaves this machine and that your message leaves no trace in the batch.
func refuses(t *testing.T, s *Service, sent *[]string, id string) {
	t.Helper()
	b, _ := s.store.Get(id)
	messages, runs := len(b.Thread), len(*sent)
	_, feedback := s.Feedback(FeedbackInput{Batch: id, Text: "Weiter", Remember: true})
	_, again := s.Regenerate(id, newNote, "")
	_, rule := s.RuleBatch(id, "Hostnamen klein")
	for name, err := range map[string]error{"feedback": feedback, "regenerate": again, "rule": rule} {
		if err == nil || !strings.Contains(err.Error(), "neuen Auftrag") {
			t.Errorf("%s: %v", name, err)
		}
	}
	for _, other := range s.store.All() {
		wait(t, s, other.ID)
	}
	if len(*sent) != runs {
		t.Errorf("sent %s", (*sent)[runs:])
	}
	if b, _ := s.store.Get(id); len(b.Thread) != messages || b.Revising {
		t.Errorf("the refused feedback is in the batch: %d messages, was %d", len(b.Thread), messages)
	}
}

// takes checks that a batch takes feedback and sends the AI all it knew before.
func takes(t *testing.T, s *Service, sent *[]string, id string, known ...string) {
	t.Helper()
	if _, err := s.Feedback(FeedbackInput{Batch: id, Text: "Weiter"}); err != nil {
		t.Fatal(err)
	}
	wait(t, s, id)
	got := (*sent)[len(*sent)-1]
	for _, text := range append(known, "Weiter") {
		if !strings.Contains(got, text) {
			t.Errorf("%q is missing: %s", text, got)
		}
	}
}

// Once a note the AI worked with is blocked, for local models only or gone, all it wrote may
// quote that note. For a provider outside this machine the batch then takes no more feedback.
func TestBarredFeedback(t *testing.T) {
	folder := ptr([]string{blockedDir, "IT/Dienste/Nebelhorn"}) // newNote stays allowed
	cases := map[string]struct {
		note   string
		change func(t *testing.T, s *Service, id string)
	}{
		"local only": {nextcloud, func(t *testing.T, s *Service, _ string) { patched(t, s, SettingsPatch{LocalOnly: folder}) }},
		"blocked":    {nextcloud, func(t *testing.T, s *Service, _ string) { patched(t, s, SettingsPatch{Block: folder}) }},
		"rule note": {device, func(t *testing.T, s *Service, _ string) {
			patched(t, s, SettingsPatch{LocalOnly: ptr([]string{design})})
		}},
		"moved": {nextcloud, func(t *testing.T, s *Service, _ string) { moveAway(t, s, nextcloud) }},
		"folder of the new note": {device, func(t *testing.T, s *Service, _ string) {
			patched(t, s, SettingsPatch{LocalOnly: ptr([]string{"IT/Dienste/Regis"})})
		}},
		"written note moved": {device, func(t *testing.T, s *Service, id string) {
			if _, err := s.DecideFile(id, newNote, "accepted"); err != nil {
				t.Fatal(err)
			}
			moveAway(t, s, newNote)
		}},
		"unknown sources": {device, func(_ *testing.T, s *Service, id string) {
			b, _ := s.store.Get(id)
			b.Sources = nil
		}},
	}
	for name, c := range cases {
		t.Run(name, func(t *testing.T) {
			s, sent, id := openAsking(t, c.note)
			c.change(t, s, id)
			refuses(t, s, sent, id)
		})
	}
}

// A restricted folder the AI got nothing from takes nothing away.
func TestUnreadRestriction(t *testing.T) {
	s, sent, id := openAsking(t, device)
	patched(t, s, SettingsPatch{LocalOnly: ptr([]string{"IT/Dienste/Nebelhorn"})})
	takes(t, s, sent, id, own, asked, secretLine)
}

// Taking back a new note leaves the batch open: Hansei removed it, nobody moved it.
func TestUndoneTakesFeedback(t *testing.T) {
	s, sent, id := openAsking(t, device)
	if _, err := s.DecideFile(id, newNote, "accepted"); err != nil {
		t.Fatal(err)
	}
	if _, err := s.UndoBatch(id); err != nil {
		t.Fatal(err)
	}
	takes(t, s, sent, id, own, asked, secretLine)
}

// A local model keeps working: nothing leaves this machine.
func TestLocalTakesFeedback(t *testing.T) {
	s, sent, id := openAsking(t, nextcloud)
	outside := s.opts.Providers
	s.opts.Providers = func(p config.Provider) (llm.Provider, error) {
		prov, err := outside(p)
		return prov.(cloud).Provider, err
	}
	clear(s.providers)
	patched(t, s, SettingsPatch{LocalOnly: ptr([]string{"IT/Dienste/Nebelhorn"})})
	takes(t, s, sent, id, own, asked, secretLine)
}

// Looking at a file again does not make its moved note a new one.
func TestReopenedStaysBarred(t *testing.T) {
	s, sent := openCloud(t)
	s.opts.Providers = proposing(sent, nextcloud, testvault.Files[nextcloud]+"\nMehr.\n")
	b, err := s.Task(TaskInput{Instruction: own})
	if err != nil {
		t.Fatal(err)
	}
	wait(t, s, b.ID)
	if _, err := s.DecideFile(b.ID, nextcloud, "rejected"); err != nil {
		t.Fatal(err)
	}
	moveAway(t, s, nextcloud)
	_, _ = s.Reopen(b.ID, nextcloud) // refused or not, the batch stays closed
	refuses(t, s, sent, b.ID)
}

// proposing is an AI outside this machine that reads a note and proposes a new text for it.
func proposing(sent *[]string, note, content string) func(config.Provider) (llm.Provider, error) {
	return func(p config.Provider) (llm.Provider, error) {
		return cloud{llm.NewScript(p.Name, func(_ context.Context, req llm.Request, call llm.CallFunc) (string, error) {
			*sent = append(*sent, req.System+req.Prompt)
			call("read_note", map[string]string{"path": note})
			call("propose_edit", map[string]any{"path": note, "content": content, "summary": "neu"})
			return "ok", nil
		})}, nil
	}
}

// A note you made at the place of a rejected new one: looking at the file again or writing it
// brings your text into the batch, so your note counts from then on.
func TestYourNoteCounts(t *testing.T) {
	const yours = "Nur für mich\n"
	cases := map[string]func(t *testing.T, s *Service, id string){
		"looked at again": func(t *testing.T, s *Service, id string) {
			if _, err := s.DecideFile(id, newNote, "rejected"); err != nil {
				t.Fatal(err)
			}
			if err := s.vault.Write(newNote, yours); err != nil {
				t.Fatal(err)
			}
			if _, err := s.Reopen(id, newNote); err != nil {
				t.Fatal(err)
			}
		},
		"written and taken back": func(t *testing.T, s *Service, id string) {
			if err := s.vault.Write(newNote, yours); err != nil {
				t.Fatal(err)
			}
			if _, err := s.DecideFile(id, newNote, "accepted"); err != nil {
				t.Fatal(err)
			}
			if _, err := s.UndoFile(id, newNote); err != nil {
				t.Fatal(err)
			}
		},
	}
	for name, change := range cases {
		t.Run(name, func(t *testing.T) {
			s, sent, id := openAsking(t, device)
			change(t, s, id)
			moveAway(t, s, newNote)
			refuses(t, s, sent, id)
		})
	}
}

// Looking at a file again carries the proposal over to your note: your text is in the batch from
// then on. If the proposal no longer fits, nothing of your note gets in and nothing changes.
func TestReopenBringsYourText(t *testing.T) {
	const yours, line = "Nur für mich", "\nMehr.\n"
	open := func(t *testing.T, note string) (*Service, *[]string, string, error) {
		s, sent := openCloud(t)
		s.opts.Providers = proposing(sent, nextcloud, testvault.Files[nextcloud]+line)
		b, err := s.Task(TaskInput{Instruction: own})
		if err != nil {
			t.Fatal(err)
		}
		wait(t, s, b.ID)
		if _, err := s.DecideFile(b.ID, nextcloud, "rejected"); err != nil {
			t.Fatal(err)
		}
		if err := s.vault.Write(nextcloud, note); err != nil {
			t.Fatal(err)
		}
		_, err = s.Reopen(b.ID, nextcloud)
		return s, sent, b.ID, err
	}

	s, sent, id, err := open(t, yours+"\n\n"+testvault.Files[nextcloud])
	if err != nil {
		t.Fatal(err)
	}
	b, _ := s.store.Get(id)
	if f, _ := b.File(nextcloud); !strings.Contains(f.Latest().Content, yours) || !strings.Contains(f.Latest().Content, line) {
		t.Errorf("proposal %q", f.Latest().Content)
	}
	takes(t, s, sent, id, yours)
	moveAway(t, s, nextcloud)
	refuses(t, s, sent, id)

	s, _, id, err = open(t, yours+"\n")
	b, _ = s.store.Get(id)
	if f, _ := b.File(nextcloud); err == nil || strings.Contains(f.Latest().Content+f.Base, yours) {
		t.Errorf("your text is in the batch, error %v", err)
	}
}

// A rule may quote a new note of its batch before that is written. The rule's batch takes
// feedback once the note is there, and closes with it.
func TestRuleFromDraft(t *testing.T) {
	restrict := map[string]func(t *testing.T, s *Service){
		"local only": func(t *testing.T, s *Service) {
			patched(t, s, SettingsPatch{LocalOnly: ptr([]string{"IT/Dienste/Regis"})})
		},
		"moved": func(t *testing.T, s *Service) { moveAway(t, s, newNote) },
	}
	for name, change := range restrict {
		t.Run(name, func(t *testing.T) {
			s, sent, id := openAsking(t, device)
			rule, err := s.RuleBatch(id, "„"+asked+"“: Ja")
			if err != nil {
				t.Fatal(err)
			}
			wait(t, s, rule.ID)
			if _, err := s.DecideFile(id, newNote, "accepted"); err != nil {
				t.Fatal(err)
			}
			takes(t, s, sent, rule.ID, asked)
			change(t, s)
			refuses(t, s, sent, rule.ID)
		})
	}
}

// Rules without the AI: the notes of the batch still count, the next round sends them.
func TestCodenameBarred(t *testing.T) {
	s, sent := openCloud(t)
	b, err := s.FromFinding(string(rules.Codename), "")
	if err != nil {
		t.Fatal(err)
	}
	moveAway(t, s, nextcloud)
	refuses(t, s, sent, b.ID)
}

// A rule to remember may quote the AI's question. Its batch closes with the notes behind that
// question: those the AI read and those the batch sent it.
func TestRuleBarred(t *testing.T) {
	const answer = "„" + asked + "“: Ja, täglich"
	from := map[string]func(t *testing.T) (*Service, *[]string, string){
		"read": func(t *testing.T) (*Service, *[]string, string) { return openAsking(t, nextcloud) },
		"code names": func(t *testing.T) (*Service, *[]string, string) {
			s, sent := openCloud(t)
			b, err := s.FromFinding(string(rules.Codename), "")
			if err != nil {
				t.Fatal(err)
			}
			return s, sent, b.ID
		},
	}
	for name, open := range from {
		t.Run(name, func(t *testing.T) {
			s, sent, id := open(t)
			rule, err := s.RuleBatch(id, answer)
			if err != nil {
				t.Fatal(err)
			}
			wait(t, s, rule.ID)
			moveAway(t, s, nextcloud)
			refuses(t, s, sent, rule.ID)
		})
	}
}

// A note the AI saw as it was after writing counts for a rule taken from that round, too.
func TestRuleFromWritten(t *testing.T) {
	s, sent, id := openAsking(t, device)
	if _, err := s.DecideFile(id, newNote, "accepted"); err != nil {
		t.Fatal(err)
	}
	takes(t, s, sent, id)
	rule, err := s.RuleBatch(id, "„"+asked+"“: Ja")
	if err != nil {
		t.Fatal(err)
	}
	wait(t, s, rule.ID)
	moveAway(t, s, newNote)
	refuses(t, s, sent, rule.ID)
}

// The template of a new note is part of the task; its folder can be restricted later, too.
func TestTemplateBarred(t *testing.T) {
	s, _, prompts := openAndon(t, andon.Docs{Complete: true, Findings: []andon.Finding{missing("kometa")}},
		func(c *config.Config) { c.Andon.Template = nextcloud })
	b, err := s.FromFinding(andon.Missing, "")
	if err != nil {
		t.Fatal(err)
	}
	wait(t, s, b.ID)
	if !strings.Contains((*prompts)[0], quoted) {
		t.Fatalf("sent %s", (*prompts)[0])
	}
	patched(t, s, SettingsPatch{LocalOnly: ptr([]string{"IT/Dienste/Nebelhorn"})})
	refuses(t, s, prompts, b.ID)
}

// An imported batch takes feedback as long as all notes the old tool worked on may go out, also
// those the import left out: its proposals may quote them. One that is not there may have been
// moved before the import.
func TestImportFeedback(t *testing.T) {
	const proposed = "NAS im Studio, neu."
	cases := map[string]struct {
		localOnly string
		beside    string // another proposal in the same folder
		moved     bool   // it was moved away before the import
		want      bool
	}{
		"free":            {dienste, "", false, true},
		"local only":      {"IT/Geräte", "", false, false},
		"blocked beside":  {dienste, "Tagebuch/2026-09-20.md", false, false},
		"unchanged there": {dienste, nextcloud, false, false},
		"moved before":    {"IT/Kein", nextcloud, true, false},
	}
	for name, c := range cases {
		t.Run(name, func(t *testing.T) {
			s, sent := openCloud(t, c.localOnly)
			queue := t.TempDir()
			put := func(note, content string) {
				file := filepath.Join(queue, "batch-a-geraete", note+".proposed")
				if err := os.MkdirAll(filepath.Dir(file), 0o755); err != nil {
					t.Fatal(err)
				}
				if err := os.WriteFile(file, []byte(content), 0o600); err != nil {
					t.Fatal(err)
				}
			}
			put(device, proposed+"\n")
			if c.beside != "" {
				put(c.beside, testvault.Files[c.beside])
			}
			if c.moved {
				moveAway(t, s, c.beside)
			}
			s.cfg.ImportQueue = queue
			if n, err := s.Import(); n != 1 || err != nil {
				t.Fatal(n, err)
			}
			id := s.store.All()[0].ID
			if c.want {
				takes(t, s, sent, id, proposed)
				return
			}
			refuses(t, s, sent, id)
		})
	}
}
