package service

import (
	"context"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"git.arianw.de/shrippen/hansei/core/batch"
	"git.arianw.de/shrippen/hansei/core/config"
	"git.arianw.de/shrippen/hansei/core/llm"
	"git.arianw.de/shrippen/hansei/core/testvault"
)

// breakStore makes every save of a batch fail: a file takes the place of the batch folder.
// (File permissions would not do: the CI runs as root.)
func breakStore(t *testing.T, dataDir string) {
	t.Helper()
	dir := filepath.Join(dataDir, "batches")
	if err := os.Rename(dir, dir+".away"); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(dir, nil, 0o600); err != nil {
		t.Fatal(err)
	}
}

// openGated is open with an AI that waits for a value on gate before each run.
func openGated(t *testing.T) (s *Service, dataDir string, gate chan struct{}) {
	t.Helper()
	c := testvault.New(t)
	c.Providers = []config.Provider{{Name: "script", Kind: "script", Model: "script"}}
	c.Provider = "script"
	dataDir, gate = t.TempDir(), make(chan struct{}, 8)
	s, err := Open(c, Options{DataDir: dataDir, Lang: "de", Providers: func(p config.Provider) (llm.Provider, error) {
		return llm.NewScript(p.Name, func(ctx context.Context, req llm.Request, call llm.CallFunc) (string, error) {
			select {
			case <-gate:
			case <-ctx.Done():
				return "", ctx.Err()
			}
			return scriptModel(ctx, req, call)
		}), nil
	}})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(s.Close)
	return s, dataDir, gate
}

// wantError waits for an error event that names the failed save.
func wantError(t *testing.T, events <-chan Event) {
	t.Helper()
	timeout := time.After(5 * time.Second)
	for {
		select {
		case e := <-events:
			if e.Kind == EventError && strings.Contains(e.Text, "nicht gespeichert") {
				return
			}
		case <-timeout:
			t.Fatal("no error event for the failed save")
		}
	}
}

func wantUnsaved(t *testing.T, sum BatchSummary) {
	t.Helper()
	if !strings.Contains(sum.Error, "nicht gespeichert") {
		t.Errorf("batch does not say it is unsaved: error = %q", sum.Error)
	}
}

func TestCreateReportsFailedSave(t *testing.T) {
	s, dir, gate := openGated(t)
	events, stop := s.Subscribe()
	defer stop()
	sum, err := s.Task(TaskInput{Instruction: "Secrets"})
	if err != nil {
		t.Fatal(err)
	}
	breakStore(t, dir)
	gate <- struct{}{}
	b := wait(t, s, sum.ID)
	wantError(t, events)
	wantUnsaved(t, b.BatchSummary)
}

func TestRevisionReportsFailedSave(t *testing.T) {
	s, dir, gate := openGated(t)
	gate <- struct{}{}
	sum, _ := s.Task(TaskInput{Instruction: "Secrets"})
	wait(t, s, sum.ID)
	events, stop := s.Subscribe()
	defer stop()
	if _, err := s.Feedback(FeedbackInput{Batch: sum.ID, Scope: "batch", Text: "Backup läuft über Borg."}); err != nil {
		t.Fatal(err)
	}
	breakStore(t, dir)
	gate <- struct{}{}
	b := wait(t, s, sum.ID)
	wantError(t, events)
	wantUnsaved(t, b.BatchSummary)
}

// The next save that works takes the notice away again.
func TestSavedAgainClearsNotice(t *testing.T) {
	s, dir, gate := openGated(t)
	sum, _ := s.Task(TaskInput{Instruction: "Secrets"})
	breakStore(t, dir)
	gate <- struct{}{}
	b := wait(t, s, sum.ID)
	wantUnsaved(t, b.BatchSummary)

	batches := filepath.Join(dir, "batches")
	if err := os.Remove(batches); err != nil {
		t.Fatal(err)
	}
	if err := os.Rename(batches+".away", batches); err != nil {
		t.Fatal(err)
	}
	fv, err := s.File(b.ID, nextcloud, "split", 3, false)
	if err != nil {
		t.Fatal(err)
	}
	res, err := s.Decide(b.ID, nextcloud, fv.Hunks[0].ID, "accepted", "")
	if err != nil || res.Batch.Error != "" {
		t.Errorf("after a good save: %v, error = %q", err, res.Batch.Error)
	}
}

func TestSuggestionReportsFailedSave(t *testing.T) {
	s, dir, gate := openGated(t)
	gate <- struct{}{}
	sum, _ := s.Task(TaskInput{Instruction: "Secrets"})
	wait(t, s, sum.ID)
	s.store.Lock()
	b, _ := s.store.Get(sum.ID)
	b.Suggestions = []batch.Suggestion{{ID: "s1", Text: "Kein Restic", Status: batch.SuggestionOpen}}
	s.store.Unlock()
	breakStore(t, dir)
	if _, err := s.Suggestion(sum.ID, "s1", false); err == nil {
		t.Error("dismissing a suggestion reported no error")
	}
}

// A batch whose note could not be written and which could not be saved names both errors.
func TestDecideReportsBothErrors(t *testing.T) {
	s, dir, gate := openGated(t)
	gate <- struct{}{}
	sum, _ := s.Task(TaskInput{Instruction: "Secrets"})
	b := wait(t, s, sum.ID)
	fv, _ := s.File(b.ID, nextcloud, "split", 3, false)

	// The changed line is gone from the note, so the change no longer fits.
	if err := os.WriteFile(filepath.Join(s.cfg.Vault, nextcloud), []byte("# Nextcloud\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	breakStore(t, dir)
	_, err := s.Decide(b.ID, nextcloud, fv.Hunks[0].ID, "accepted", "")
	if err == nil || !strings.Contains(err.Error(), "passt nicht mehr") || !strings.Contains(err.Error(), "nicht gespeichert") {
		t.Errorf("err = %v", err)
	}
}

// At start nobody listens yet: the first front end that subscribes gets the error.
func TestRestartReportsFailedSave(t *testing.T) {
	s, dir, _ := openGated(t)
	sum, _ := s.Task(TaskInput{Instruction: "Secrets"})
	raw, err := os.ReadFile(filepath.Join(dir, "batches", sum.ID+".json"))
	if err != nil {
		t.Fatal(err)
	}

	// A second data folder with the interrupted batch, whose temporary file cannot be written.
	next := t.TempDir()
	path := filepath.Join(next, "batches", sum.ID+".json")
	if err := os.MkdirAll(path+".tmp", 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, raw, 0o600); err != nil {
		t.Fatal(err)
	}
	r, err := Open(testvault.New(t), Options{DataDir: next, Lang: "de"})
	if err != nil {
		t.Fatal(err)
	}
	defer r.Close()
	events, stop := r.Subscribe()
	defer stop()
	wantError(t, events)
	list, _ := r.Batches()
	wantUnsaved(t, list[0])
}

// A batch that could not be stored must not stay behind as "working" for ever.
func TestTaskThatIsNotStoredLeavesNoBatch(t *testing.T) {
	s, dir, _ := openGated(t)
	breakStore(t, dir)
	if _, err := s.Task(TaskInput{Instruction: "Secrets"}); err == nil {
		t.Fatal("task reported no error")
	}
	if list, _ := s.Batches(); len(list) != 0 {
		t.Errorf("%d batches left behind", len(list))
	}
}

// The check a batch comes from is in its first save, not in a second one that may fail.
func TestFindingBatchKeepsItsRule(t *testing.T) {
	s, dir, _ := openGated(t)
	sum, err := s.FromFinding("secret", "")
	if err != nil {
		t.Fatal(err)
	}
	raw, err := os.ReadFile(filepath.Join(dir, "batches", sum.ID+".json"))
	if err != nil {
		t.Fatal(err)
	}
	if sum.Rule != "secret" || !strings.Contains(string(raw), `"rule": "secret"`) {
		t.Errorf("rule %q, stored:\n%s", sum.Rule, raw)
	}
}

// An action that reports an error and starts nothing must leave the batch as it was: a
// suggestion stays open, feedback does not leave the batch waiting for an AI run.
func TestFailedActionChangesNothing(t *testing.T) {
	s, dir, gate := openGated(t)
	gate <- struct{}{}
	sum, _ := s.Task(TaskInput{Instruction: "Secrets"})
	wait(t, s, sum.ID)
	s.store.Lock()
	b, _ := s.store.Get(sum.ID)
	b.Suggestions = []batch.Suggestion{{ID: "s1", Text: "Kein Restic", Status: batch.SuggestionOpen}}
	thread := len(b.Thread)
	s.store.Unlock()
	breakStore(t, dir)

	if _, err := s.Suggestion(sum.ID, "s1", true); err == nil {
		t.Error("accepting a suggestion reported no error")
	}
	if _, err := s.Feedback(FeedbackInput{Batch: sum.ID, Scope: "batch", Text: "Borg"}); err == nil {
		t.Error("feedback reported no error")
	}
	v, _ := s.Batch(sum.ID)
	if v.Suggestions[0].Status != batch.SuggestionOpen {
		t.Errorf("suggestion is %s, want open", v.Suggestions[0].Status)
	}
	if v.Revising || len(v.Thread) != thread {
		t.Errorf("revising = %v, %d messages, want %d", v.Revising, len(v.Thread), thread)
	}
}
