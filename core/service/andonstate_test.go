package service

import (
	"context"
	"errors"
	"fmt"
	"io/fs"
	"net/http/httptest"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/zalando/go-keyring"

	"git.arianw.de/shrippen/hansei/core/andon"
	"git.arianw.de/shrippen/hansei/core/config"
	"git.arianw.de/shrippen/hansei/core/llm"
)

const (
	hookPath = "/hooks/7/geheime-signatur"
	hookEnv  = "HANSEI_KEY_ANDON_WEBHOOK"
	patience = 5 * time.Second
)

func init() { sendDelay = 20 * time.Millisecond }

// openHook opens a service that sends its state to the fake Andon.
func openHook(t *testing.T, docs andon.Docs) (*Service, *fakeAndon) {
	t.Helper()
	s, f, _ := openAndon(t, docs, func(c *config.Config) { t.Setenv(hookEnv, c.Andon.URL+hookPath) })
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

// Without a webhook there is nothing to report, also where no keyring runs (a server).
func TestNoHookNoError(t *testing.T) {
	s, _, _ := openAndon(t, andon.Docs{Complete: true}, func(*config.Config) {
		keyring.MockInitWithError(errors.New("no dbus"))
	})
	s.sendState(context.Background())
	if fv, _ := s.Findings(true); fv.Andon.Error != "" {
		t.Errorf("error %q", fv.Andon.Error)
	}
}

// After a refusal the state goes out again, even if it is the one sent before.
func TestStateAfterRefusal(t *testing.T) {
	s, f := openHook(t, andon.Docs{Complete: true})
	f.until(t, "review:0")
	f.mu.Lock()
	f.noHook = true
	f.mu.Unlock()
	sum, err := s.FromFinding("codename", "")
	if err != nil {
		t.Fatal(err)
	}
	untilError(t, s, "hansei key set andon-webhook")
	if _, err := s.FromFinding(andon.Missing, ""); err == nil || !strings.Contains(err.Error(), "no findings") {
		t.Errorf("a sending error as reason: %v", err)
	}

	f.mu.Lock()
	f.noHook = false
	f.mu.Unlock()
	if err := s.Discard(sum.ID); err != nil {
		t.Fatal(err)
	}
	untilError(t, s, "")
}

// Another address knows nothing yet and gets the state, though it did not change.
func TestNewHookGetsState(t *testing.T) {
	s, f := openHook(t, andon.Docs{Complete: true})
	f.until(t, "review:0")
	other := &fakeAndon{}
	srv := httptest.NewServer(other)
	defer srv.Close()
	t.Setenv(hookEnv, srv.URL+hookPath)
	if err := s.SetKey(config.AndonHookKey, srv.URL+hookPath); err != nil {
		t.Fatal(err)
	}
	other.until(t, "review:0")
}

// Closing breaks off a run; Andon learns that nobody works on its finding any more.
func TestCloseDuringRun(t *testing.T) {
	s, f := openHook(t, andon.Docs{Complete: true, Findings: []andon.Finding{missing("kometa")}})
	s.opts.Providers = func(p config.Provider) (llm.Provider, error) {
		return cloud{llm.NewScript(p.Name, func(ctx context.Context, _ llm.Request, _ llm.CallFunc) (string, error) {
			<-ctx.Done()
			return "", ctx.Err()
		})}, nil
	}
	if _, err := s.FromFinding(andon.Missing, ""); err != nil {
		t.Fatal(err)
	}
	f.until(t, "claimed:[docs.missing:regis/kometa]")
	s.Close()
	f.until(t, "claimed:[] ")
}
