package service

import (
	"fmt"
	"io/fs"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"git.arianw.de/shrippen/hansei/core/andon"
	"git.arianw.de/shrippen/hansei/core/config"
)

const (
	hookPath = "/hooks/7/geheime-signatur"
	patience = 5 * time.Second
)

func init() { sendDelay = 20 * time.Millisecond }

// openHook opens a service that sends its state to the fake Andon.
func openHook(t *testing.T, docs andon.Docs) (*Service, *fakeAndon) {
	t.Helper()
	s, f, _ := openAndon(t, docs, func(c *config.Config) { t.Setenv("HANSEI_KEY_ANDON_WEBHOOK", c.Andon.URL+hookPath) })
	return s, f
}

// until waits for a state that has want in its printed form.
func (f *fakeAndon) until(t *testing.T, want string) {
	t.Helper()
	last := ""
	for end := time.Now().Add(patience); time.Now().Before(end); time.Sleep(5 * time.Millisecond) {
		f.mu.Lock()
		if n := len(f.states); n > 0 {
			last = fmt.Sprint(f.states[n-1])
		}
		f.mu.Unlock()
		if strings.Contains(last, want) {
			return
		}
	}
	t.Fatalf("no state with %q, last %s", want, last)
}

func (f *fakeAndon) count() int {
	f.mu.Lock()
	defer f.mu.Unlock()
	return len(f.states)
}

func TestStateReachesAndon(t *testing.T) {
	s, f := openHook(t, andon.Docs{Complete: true, Findings: []andon.Finding{missing("kometa")}})
	f.until(t, "claimed:[] conformity:0.")

	// An open batch claims its finding.
	sum, err := s.FromFinding(andon.Missing, "")
	if err != nil {
		t.Fatal(err)
	}
	wait(t, s, sum.ID)
	f.until(t, "claimed:[docs.missing:regis/kometa]")
	if err := s.Discard(sum.ID); err != nil {
		t.Fatal(err)
	}
	f.until(t, "claimed:[] ")

	// Nothing new, nothing sent.
	n := f.count()
	s.wakeAndon()
	time.Sleep(10 * sendDelay)
	if f.count() != n {
		t.Error("the same state was sent twice")
	}
}

// A state that did not arrive goes out with the next change; no message shows the address.
func TestStateRetries(t *testing.T) {
	s, f := openHook(t, andon.Docs{Complete: true})
	f.until(t, "review:0")
	f.set(true, andon.Docs{Complete: true})
	sum, err := s.FromFinding("codename", "")
	if err != nil {
		t.Fatal(err)
	}
	wait(t, s, sum.ID)
	untilError(t, s, "Stand nicht an andon gesendet")

	f.set(false, andon.Docs{Complete: true})
	s.wakeAndon()
	f.until(t, "review:1")
	untilError(t, s, "")

	f.mu.Lock()
	f.noHook = true
	f.mu.Unlock()
	if err := s.Discard(sum.ID); err != nil {
		t.Fatal(err)
	}
	untilError(t, s, "hansei key set andon-webhook")
}

func untilError(t *testing.T, s *Service, want string) {
	t.Helper()
	got := ""
	for end := time.Now().Add(patience); time.Now().Before(end); time.Sleep(5 * time.Millisecond) {
		s.docs.mu.Lock()
		got = s.docs.sendError
		s.docs.mu.Unlock()
		if strings.Contains(got, "geheime-signatur") {
			t.Fatalf("the address shows: %s", got)
		}
		if got == want || want != "" && strings.Contains(got, want) {
			return
		}
	}
	t.Fatalf("error %q, want %q", got, want)
}

// A command ends right after its change: closing sends it.
func TestCloseSendsState(t *testing.T) {
	s, f := openHook(t, andon.Docs{Complete: true})
	f.until(t, "review:0")
	sum, err := s.FromFinding("codename", "")
	if err != nil {
		t.Fatal(err)
	}
	wait(t, s, sum.ID)
	s.Close()
	f.mu.Lock()
	defer f.mu.Unlock()
	if last := f.states[len(f.states)-1]; last["review"] != 1.0 {
		t.Errorf("last state %v", last)
	}
}

// Sending leaves the vault alone, and an address that is none is refused.
func TestStateNeedsNoNote(t *testing.T) {
	s, f := openHook(t, andon.Docs{Complete: true})
	before := files(t, s.cfg.Vault)
	sum, err := s.FromFinding("codename", "")
	if err != nil {
		t.Fatal(err)
	}
	wait(t, s, sum.ID)
	f.until(t, "review:1")
	if after := files(t, s.cfg.Vault); after != before {
		t.Errorf("vault changed:\n%s\n%s", before, after)
	}
	if err := s.SetKey(config.AndonHookKey, "geheim"); err == nil {
		t.Error("took an address without http")
	}
}

func files(t *testing.T, root string) string {
	t.Helper()
	var out []string
	err := filepath.WalkDir(root, func(p string, d fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		info, err := d.Info()
		out = append(out, fmt.Sprint(p, info.Size(), info.ModTime()))
		return err
	})
	if err != nil {
		t.Fatal(err)
	}
	return strings.Join(out, "\n")
}
