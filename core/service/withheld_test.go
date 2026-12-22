package service

import (
	"context"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"git.arianw.de/shrippen/hansei/core/agent"
	"git.arianw.de/shrippen/hansei/core/andon"
	"git.arianw.de/shrippen/hansei/core/batch"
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

// The folder of a note is restricted after the AI had read it: later rounds no longer repeat
// what the task quoted or the AI wrote about it. Your own task stays.
func TestFeedbackWithheld(t *testing.T) {
	const own = "Bitte die Backups prüfen"
	restrict := map[string]SettingsPatch{
		"local only": {LocalOnly: ptr([]string{dienste})},
		"blocked":    {Block: ptr([]string{"Tagebuch", dienste})},
	}
	for name, patch := range restrict {
		s, sent := openCloud(t)
		fromFinding, err := s.FromFinding(string(rules.DeadLink), "")
		if err != nil {
			t.Fatal(err)
		}
		wait(t, s, fromFinding.ID)
		typed, err := s.Task(TaskInput{Instruction: own})
		if err != nil {
			t.Fatal(err)
		}
		wait(t, s, typed.ID)
		if _, err := s.SetSettings(patch); err != nil {
			t.Fatal(err)
		}

		for _, id := range []string{fromFinding.ID, typed.ID} {
			*sent = nil
			if _, err := s.Feedback(FeedbackInput{Batch: id, Text: "Mach weiter"}); err != nil {
				t.Fatal(err)
			}
			wait(t, s, id)
			got := (*sent)[0]
			if strings.Contains(got, quoted) || strings.Contains(got, asked) {
				t.Errorf("%s: sent %s", name, got)
			}
			if !strings.Contains(got, "Mach weiter") || strings.Contains(got, own) != (id == typed.ID) {
				t.Errorf("%s: your words are missing: %s", name, got)
			}
		}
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
)

// after runs one round of an AI that reads the note, asks about it and proposes a new note
// with its text. Then it changes something, sends the feedback and returns what the AI got.
func after(t *testing.T, note string, change func(s *Service, id string), feedback string) string {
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
	b, err := s.Task(TaskInput{Instruction: "Backups prüfen", Scope: []string{"IT/Geräte", "IT/Dienste/Regis", "IT/Dienste/Nebelhorn"}})
	if err != nil {
		t.Fatal(err)
	}
	wait(t, s, b.ID)
	change(s, b.ID)
	if _, err := s.Feedback(FeedbackInput{Batch: b.ID, Text: feedback}); err != nil {
		t.Fatal(err)
	}
	wait(t, s, b.ID)
	return (*sent)[len(*sent)-1]
}

func patched(t *testing.T, patch SettingsPatch) func(*Service, string) {
	return func(s *Service, _ string) {
		t.Helper()
		if _, err := s.SetSettings(patch); err != nil {
			t.Fatal(err)
		}
	}
}

// All the AI wrote may quote a note it must not get any more: its question, also in front of
// your answer as the app sends it, and its proposal for another note.
func TestWithheldEverywhere(t *testing.T) {
	answer := "„" + asked + "“: Ja, täglich"
	other := ptr([]string{"IT/Dienste/Nebelhorn"}) // newNote stays allowed
	cases := map[string]struct {
		note   string
		change func(*Service, string)
	}{
		"local only": {nextcloud, patched(t, SettingsPatch{LocalOnly: other})},
		"blocked":    {nextcloud, patched(t, SettingsPatch{Block: other})},
		"rule note":  {device, patched(t, SettingsPatch{LocalOnly: ptr([]string{design})})},
		"moved": {nextcloud, func(s *Service, _ string) {
			root := s.cfg.Vault
			if err := os.Rename(filepath.Join(root, nextcloud), filepath.Join(root, "Tagebuch/Nextcloud.md")); err != nil {
				t.Fatal(err)
			}
		}},
		"unknown sources": {device, func(s *Service, id string) {
			b, _ := s.store.Get(id)
			b.Sources = nil
		}},
	}
	for name, c := range cases {
		t.Run(name, func(t *testing.T) {
			got := after(t, c.note, c.change, answer)
			if strings.Contains(got, asked) || strings.Contains(got, secretLine) {
				t.Errorf("sent %s", got)
			}
			if !strings.Contains(got, "Ja, täglich") || !strings.Contains(got, newNote) {
				t.Errorf("your answer or the note's path is missing: %s", got)
			}
		})
	}
}

// A restricted folder the AI got nothing from takes nothing away.
func TestUnreadRestriction(t *testing.T) {
	got := after(t, device, patched(t, SettingsPatch{LocalOnly: ptr([]string{"IT/Dienste/Nebelhorn"})}), "Ja")
	if !strings.Contains(got, asked) || !strings.Contains(got, secretLine) {
		t.Errorf("sent %s", got)
	}
}

// A rule to remember starts its own batch: the quoted question stays out of it, too.
func TestRuleWithheld(t *testing.T) {
	answer := "„" + asked + "“: Ja, täglich"
	got := after(t, nextcloud, func(s *Service, id string) {
		patched(t, SettingsPatch{LocalOnly: ptr([]string{"IT/Dienste/Nebelhorn"})})(s, id)
		b, err := s.RuleBatch(id, answer)
		if err != nil {
			t.Fatal(err)
		}
		if v := wait(t, s, b.ID); strings.Contains(v.Instruction, asked) || !strings.Contains(v.Instruction, "Ja, täglich") {
			t.Errorf("rule task: %s", v.Instruction)
		}
	}, "Ja")
	if strings.Contains(got, asked) {
		t.Errorf("sent %s", got)
	}

	s, sent := openCloud(t)
	typed, err := s.Task(TaskInput{Instruction: "Backups"})
	if err != nil {
		t.Fatal(err)
	}
	wait(t, s, typed.ID)
	rule, err := s.RuleBatch(typed.ID, answer)
	if err != nil {
		t.Fatal(err)
	}
	wait(t, s, rule.ID)
	patched(t, SettingsPatch{LocalOnly: ptr([]string{dienste})})(s, "")
	if _, err := s.Feedback(FeedbackInput{Batch: rule.ID, Text: "Kürzer"}); err != nil {
		t.Fatal(err)
	}
	wait(t, s, rule.ID)
	if got := (*sent)[len(*sent)-1]; strings.Contains(got, asked) {
		t.Errorf("restricted later: sent %s", got)
	}
}

// The template of a new note is part of the task; its folder can be restricted later, too.
func TestTemplateWithheld(t *testing.T) {
	s, _, prompts := openAndon(t, andon.Docs{Complete: true, Findings: []andon.Finding{missing("kometa")}},
		func(c *config.Config) { c.Andon.Template = nextcloud })
	b, err := s.FromFinding(andon.Missing, "")
	if err != nil {
		t.Fatal(err)
	}
	wait(t, s, b.ID)
	patched(t, SettingsPatch{LocalOnly: ptr([]string{"IT/Dienste/Nebelhorn"})})(s, "")
	if _, err := s.Feedback(FeedbackInput{Batch: b.ID, Text: "Ja"}); err != nil {
		t.Fatal(err)
	}
	wait(t, s, b.ID)
	if got := *prompts; !strings.Contains(got[0], quoted) || strings.Contains(got[1], quoted) {
		t.Errorf("first %s\nthen %s", got[0], got[1])
	}
}

// A rule taken from a batch with unknown sources does not make them known: the AI's question
// in it stays here. A rule in your own words stays readable for the AI.
func TestRuleSources(t *testing.T) {
	for text, want := range map[string]bool{"„" + asked + "“: Ja": false, "Hostnamen klein": true} {
		s, sent := openCloud(t)
		b, err := s.Task(TaskInput{Instruction: "Backups"})
		if err != nil {
			t.Fatal(err)
		}
		wait(t, s, b.ID)
		from, _ := s.store.Get(b.ID)
		from.Sources = nil
		s.providers["script"] = llm.NewScript("script", func(context.Context, llm.Request, llm.CallFunc) (string, error) { return "ok", nil })
		rule, err := s.RuleBatch(b.ID, text)
		if err != nil {
			t.Fatal(err)
		}
		wait(t, s, rule.ID)
		delete(s.providers, "script") // the same name now leads outside
		if _, err := s.Feedback(FeedbackInput{Batch: rule.ID, Text: "Kürzer"}); err != nil {
			t.Fatal(err)
		}
		wait(t, s, rule.ID)
		if got := (*sent)[len(*sent)-1]; strings.Contains(got, text) != want {
			t.Errorf("%s: sent %s", text, got)
		}
	}
}

// Taking back a new note leaves the conversation: Hansei removed it, nobody moved it.
func TestUndoneKeepsContext(t *testing.T) {
	for name, addition := range map[string]bool{"written once": false, "with an addition": true} {
		t.Run(name, func(t *testing.T) {
			got := after(t, device, func(s *Service, id string) {
				if _, err := s.DecideFile(id, newNote, "accepted"); err != nil {
					t.Fatal(err)
				}
				b, _ := s.store.Get(id)
				b.Sources = append(b.Sources, newNote) // the AI read it in a later round
				if addition {
					written := secretLine + "\n"
					s.addProposals(b, []agent.Proposal{{Path: newNote, Base: written, Content: written + "Mehr.\n", Exists: true}}, batch.AuthorAI, "")
				}
				if _, err := s.UndoBatch(id); err != nil {
					t.Fatal(err)
				}
			}, "Weiter")
			if !strings.Contains(got, asked) {
				t.Errorf("sent %s", got)
			}
		})
	}
}

// A note of the batch itself was sent with it, whoever proposed the change. Once it is moved
// away, nothing of it goes out again.
func TestMovedBatchNote(t *testing.T) {
	const own = "Nur für mich"
	move := func(s *Service, note string) {
		t.Helper()
		if err := os.Rename(filepath.Join(s.cfg.Vault, note), filepath.Join(s.cfg.Vault, "Tagebuch", filepath.Base(note))); err != nil {
			t.Fatal(err)
		}
	}

	s, sent := openCloud(t)
	b, err := s.FromFinding(string(rules.Codename), "")
	if err != nil {
		t.Fatal(err)
	}
	move(s, nextcloud)
	if _, err := s.Feedback(FeedbackInput{Batch: b.ID, Text: "Weiter"}); err != nil {
		t.Fatal(err)
	}
	wait(t, s, b.ID)
	if got := (*sent)[0]; strings.Contains(got, quoted) {
		t.Errorf("code names: sent %s", got)
	}

	got := after(t, device, func(s *Service, id string) {
		if _, err := s.DecideFile(id, newNote, "accepted"); err != nil {
			t.Fatal(err)
		}
		b, _ := s.store.Get(id)
		b.AddMessage(batch.Message{Role: batch.AuthorAI, Text: own + "?", Question: true}) // seen in current_note
		move(s, newNote)
	}, "Weiter")
	if strings.Contains(got, own) {
		t.Errorf("written note: sent %s", got)
	}
}

// An imported proposal goes to the AI as long as all notes the old tool worked on may, also
// those the import left out: it may quote them.
func TestImportFeedback(t *testing.T) {
	const proposed = "NAS im Studio, neu."
	cases := map[string]struct {
		localOnly string
		beside    string // another proposal in the same folder
		want      bool
	}{
		"free":            {dienste, "", true},
		"local only":      {"IT/Geräte", "", false},
		"blocked beside":  {dienste, "Tagebuch/2026-09-20.md", false},
		"unchanged there": {dienste, nextcloud, false},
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
			s.cfg.ImportQueue = queue
			if n, err := s.Import(); n != 1 || err != nil {
				t.Fatal(n, err)
			}
			id := s.store.All()[0].ID
			if _, err := s.Feedback(FeedbackInput{Batch: id, Text: "Kürzer"}); err != nil {
				t.Fatal(err)
			}
			wait(t, s, id)
			if got := (*sent)[0]; strings.Contains(got, proposed) != c.want {
				t.Errorf("sent %s", got)
			}
		})
	}
}
