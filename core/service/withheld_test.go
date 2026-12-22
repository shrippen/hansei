package service

import (
	"context"
	"strings"
	"testing"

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
