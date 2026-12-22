package service

import (
	"context"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"git.arianw.de/shrippen/hansei/core/andon"
	"git.arianw.de/shrippen/hansei/core/batch"
	"git.arianw.de/shrippen/hansei/core/config"
	"git.arianw.de/shrippen/hansei/core/llm"
)

const (
	firstText  = "# Kometa\n\n## Fallen\n"
	secondText = "# Kometa\n\n## Fallen\nPort 80 belegt.\n"
	thirdText  = "# Kometa\n\n## Fallen\nPort 80 belegt.\n\n## Restore\nAus restic.\n"
)

// openAnswered accepts a new note first and answers the AI's question about it afterwards.
func openAnswered(t *testing.T) (*Service, string, string) {
	t.Helper()
	s, _, _ := openAndon(t, andon.Docs{Complete: true, Findings: []andon.Finding{missing("kometa")}}, nil)
	runs := 0
	s.opts.Providers = func(p config.Provider) (llm.Provider, error) {
		return cloud{llm.NewScript(p.Name, func(_ context.Context, req llm.Request, call llm.CallFunc) (string, error) {
			if runs++; runs > 1 {
				if !strings.Contains(req.Prompt, `status="applied"`) {
					t.Errorf("the AI does not hear that the note is written:\n%s", req.Prompt)
				}
				text := secondText
				if runs > 2 {
					text = thirdText
				}
				call("propose_edit", map[string]any{"path": newNote, "content": text, "summary": "Fallen"})
				return "eingetragen", nil
			}
			call("propose_edit", map[string]any{"path": newNote, "content": firstText, "summary": "neu"})
			call("ask_user", map[string]string{"question": "Fallen?"})
			return "ok", nil
		})}, nil
	}
	sum, err := s.FromFinding(andon.Missing, "")
	if err != nil {
		t.Fatal(err)
	}
	wait(t, s, sum.ID)
	if _, err := s.DecideFile(sum.ID, newNote, "accepted"); err != nil {
		t.Fatal(err)
	}
	if _, err := s.Feedback(FeedbackInput{Batch: sum.ID, Text: "Port 80 belegt"}); err != nil {
		t.Fatal(err)
	}
	wait(t, s, sum.ID)
	return s, sum.ID, filepath.Join(s.cfg.Vault, filepath.FromSlash(newNote))
}

func status(t *testing.T, s *Service, id string) (batch.FileStatus, batch.Status) {
	t.Helper()
	b, err := s.store.Get(id)
	if err != nil {
		t.Fatal(err)
	}
	return b.Files[0].Status, b.Status
}

// An answer after accepting becomes a new proposal on top of the written note; undoing the
// batch takes both writes back.
func TestAnswerAfterAccept(t *testing.T) {
	s, id, full := openAnswered(t)
	if f, b := status(t, s, id); f != batch.FileOpen || b != batch.StatusReview {
		t.Fatalf("file %s, batch %s: the answer is lost", f, b)
	}
	if got, _ := os.ReadFile(full); string(got) != firstText {
		t.Errorf("written without being accepted: %q", got)
	}
	v, _ := s.File(id, newNote, "unified", 3, true)
	if len(v.Hunks) != 1 {
		t.Errorf("%d changes, want only the answer", len(v.Hunks))
	}
	if _, err := s.DecideFile(id, newNote, "accepted"); err != nil {
		t.Fatal(err)
	}
	if got, _ := os.ReadFile(full); string(got) != secondText {
		t.Errorf("note %q", got)
	}
	if _, err := s.UndoBatch(id); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(full); !os.IsNotExist(err) {
		t.Errorf("the first write stays: %v", err)
	}
}

// Rejecting the addition leaves the note as it was accepted, and it can still be undone.
func TestRejectAnswer(t *testing.T) {
	s, id, full := openAnswered(t)
	if _, err := s.DecideFile(id, newNote, "rejected"); err != nil {
		t.Fatal(err)
	}
	if f, b := status(t, s, id); f != batch.FileApplied || b != batch.StatusDone {
		t.Errorf("file %s, batch %s", f, b)
	}
	if got, _ := os.ReadFile(full); string(got) != firstText {
		t.Errorf("note %q", got)
	}
	if _, err := s.UndoFile(id, newNote); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(full); !os.IsNotExist(err) {
		t.Errorf("not undone: %v", err)
	}
}

// Each undo takes back one write. The addition is open again, and your own edit between the
// two writes survives.
func TestUndoStepByStep(t *testing.T) {
	s, id, full := openAnswered(t)
	mine := firstText + "\n## Restore\nMeins.\n"
	if err := os.WriteFile(full, []byte(mine), 0o600); err != nil {
		t.Fatal(err)
	}
	if _, err := s.DecideFile(id, newNote, "accepted"); err != nil {
		t.Fatal(err)
	}
	if list, _ := s.Journal(0); len(list) != 2 || list[0].Covered || !list[1].Covered {
		t.Errorf("only the last write can be undone: %+v", list)
	}
	if _, err := s.UndoFile(id, newNote); err != nil {
		t.Fatal(err)
	}
	if f, b := status(t, s, id); f != batch.FileOpen || b != batch.StatusReview {
		t.Errorf("file %s, batch %s", f, b)
	}
	if _, err := s.UndoBatch(id); err == nil {
		t.Error("undone although you changed the note in between")
	}
	if _, err := s.DecideFile(id, newNote, "accepted"); err != nil {
		t.Fatal(err)
	}
	if got, _ := os.ReadFile(full); !strings.Contains(string(got), "Meins.") {
		t.Errorf("accepting again removed your own text: %q", got)
	}
	if _, err := s.UndoFile(id, newNote); err != nil {
		t.Fatal(err)
	}
	if got, _ := os.ReadFile(full); string(got) != mine {
		t.Errorf("note %q", got)
	}
}

// Opening the addition again does not forget the first write.
func TestReopenKeepsFirstWrite(t *testing.T) {
	s, id, full := openAnswered(t)
	if _, err := s.Reopen(id, newNote); err != nil {
		t.Fatal(err)
	}
	if _, err := s.DecideFile(id, newNote, "rejected"); err != nil {
		t.Fatal(err)
	}
	if f, _ := status(t, s, id); f != batch.FileApplied {
		t.Errorf("file %s, but the note is in the vault", f)
	}
	if _, err := s.UndoBatch(id); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(full); !os.IsNotExist(err) {
		t.Errorf("not undone: %v", err)
	}

	// A file of an older version kept the entry of its undone write.
	b, _ := s.store.Get(id)
	b.Files[0].Journal = s.journal.List(0)[0].ID
	if _, err := s.Reopen(id, newNote); err != nil {
		t.Fatal(err)
	}
	if _, err := s.DecideFile(id, newNote, "rejected"); err != nil {
		t.Fatal(err)
	}
	if f, _ := status(t, s, id); f != batch.FileSkipped {
		t.Errorf("file %s, but nothing is written", f)
	}
}

// A rejected note stays rejected: the AI hears it instead of "stored".
func TestAnswerAfterReject(t *testing.T) {
	s, _, _ := openAndon(t, andon.Docs{Complete: true, Findings: []andon.Finding{missing("kometa")}}, nil)
	said := ""
	s.opts.Providers = func(p config.Provider) (llm.Provider, error) {
		return cloud{llm.NewScript(p.Name, func(_ context.Context, _ llm.Request, call llm.CallFunc) (string, error) {
			said, _ = call("propose_edit", map[string]any{"path": newNote, "content": firstText + said, "summary": "neu"})
			return "ok", nil
		})}, nil
	}
	sum, err := s.FromFinding(andon.Missing, "")
	if err != nil {
		t.Fatal(err)
	}
	wait(t, s, sum.ID)
	if _, err := s.DecideFile(sum.ID, newNote, "rejected"); err != nil {
		t.Fatal(err)
	}
	if _, err := s.Feedback(FeedbackInput{Batch: sum.ID, Text: "Port 80 belegt"}); err != nil {
		t.Fatal(err)
	}
	wait(t, s, sum.ID)
	if !strings.Contains(said, "rejected") {
		t.Errorf("the AI heard %q", said)
	}
}

// addAfter accepts the first addition and has the AI propose the second one.
func addAfter(t *testing.T, s *Service, id string) {
	t.Helper()
	if _, err := s.DecideFile(id, newNote, "accepted"); err != nil {
		t.Fatal(err)
	}
	if _, err := s.Feedback(FeedbackInput{Batch: id, Text: "Aus restic"}); err != nil {
		t.Fatal(err)
	}
	wait(t, s, id)
}

// With two additions, undo offers again what it took back, and what was still open with it.
// A rejected one does not come back.
func TestUndoSecondAddition(t *testing.T) {
	cases := map[string]struct {
		decision string // on the second addition, "" leaves it open
		undos    int
		want     string
	}{"open": {"", 1, thirdText}, "rejected": {"rejected", 1, secondText}, "accepted": {"accepted", 2, thirdText}}
	for name, c := range cases {
		t.Run(name, func(t *testing.T) {
			s, id, full := openAnswered(t)
			addAfter(t, s, id)
			if c.decision != "" {
				if _, err := s.DecideFile(id, newNote, c.decision); err != nil {
					t.Fatal(err)
				}
			}

			for range c.undos {
				if _, err := s.UndoFile(id, newNote); err != nil {
					t.Fatal(err)
				}
			}
			if got, _ := os.ReadFile(full); string(got) != firstText {
				t.Errorf("note after undo %q", got)
			}
			if _, err := s.DecideFile(id, newNote, "accepted"); err != nil {
				t.Fatal(err)
			}
			if got, _ := os.ReadFile(full); string(got) != c.want {
				t.Errorf("note after accepting again %q", got)
			}
		})
	}
}

// Your own text between the additions is neither lost nor written twice.
func TestUndoWithOwnText(t *testing.T) {
	const own = "\n## Eigenes\nMeins.\n"
	s, id, full := openAnswered(t)
	if err := os.WriteFile(full, []byte(firstText+own), 0o600); err != nil {
		t.Fatal(err)
	}
	if _, err := s.DecideFile(id, newNote, "accepted"); err != nil {
		t.Fatal(err)
	}
	if _, err := s.UndoFile(id, newNote); err != nil {
		t.Fatal(err)
	}
	v, _ := s.File(id, newNote, "unified", 3, true)
	if v.Stale || len(v.Hunks) != 1 {
		t.Errorf("stale %v, %d changes, want only the answer", v.Stale, len(v.Hunks))
	}
	if _, err := s.DecideFile(id, newNote, "accepted"); err != nil {
		t.Fatal(err)
	}
	if got, _ := os.ReadFile(full); string(got) != secondText+own {
		t.Errorf("note %q", got)
	}
}

// Undoing the batch and opening the note again offers everything, open or accepted before.
func TestUndoBatchOffersAll(t *testing.T) {
	for _, decision := range []string{"", "accepted"} {
		t.Run(decision, func(t *testing.T) {
			s, id, full := openAnswered(t)
			addAfter(t, s, id)
			if decision != "" {
				if _, err := s.DecideFile(id, newNote, decision); err != nil {
					t.Fatal(err)
				}
			}
			if _, err := s.UndoBatch(id); err != nil {
				t.Fatal(err)
			}
			if _, err := s.Reopen(id, newNote); err != nil {
				t.Fatal(err)
			}
			if _, err := s.DecideFile(id, newNote, "accepted"); err != nil {
				t.Fatal(err)
			}
			if got, _ := os.ReadFile(full); string(got) != thirdText {
				t.Errorf("note %q", got)
			}
		})
	}
}
