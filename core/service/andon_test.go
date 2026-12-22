package service

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/zalando/go-keyring"

	"git.arianw.de/shrippen/hansei/core/andon"
	"git.arianw.de/shrippen/hansei/core/config"
	"git.arianw.de/shrippen/hansei/core/llm"
	"git.arianw.de/shrippen/hansei/core/testvault"
)

const (
	andonToken = "lese-token"
	tokenEnv   = "HANSEI_KEY_ANDON"
	secretNote = "Tagebuch/2026-09-20.md" // in a blocked folder
)

// fakeAndon answers /api/docs with docs and fails when down.
type fakeAndon struct {
	mu    sync.Mutex
	docs  andon.Docs
	down  bool
	calls int

	states []map[string]any // bodies of the webhook
	noHook bool
}

func (f *fakeAndon) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	f.mu.Lock()
	defer f.mu.Unlock()
	if r.Method == http.MethodPost {
		f.hook(w, r)
		return
	}
	f.calls++
	switch {
	case f.down:
		w.WriteHeader(http.StatusBadGateway)
	case r.Header.Get("Authorization") != "Bearer "+andonToken:
		w.WriteHeader(http.StatusUnauthorized)
	default:
		_ = json.NewEncoder(w).Encode(f.docs)
	}
}

func (f *fakeAndon) hook(w http.ResponseWriter, r *http.Request) {
	switch {
	case f.down:
		w.WriteHeader(http.StatusBadGateway)
	case f.noHook || r.URL.Path != hookPath:
		http.NotFound(w, r)
	default:
		var body map[string]map[string]any
		_ = json.NewDecoder(r.Body).Decode(&body)
		f.states = append(f.states, body["state"])
		w.WriteHeader(http.StatusNoContent)
	}
}

func (f *fakeAndon) set(down bool, docs andon.Docs) {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.down, f.docs = down, docs
}

func missing(stack string) andon.Finding {
	return andon.Finding{ID: "docs.missing:regis/" + stack, Rule: andon.Missing, Host: "regis", Stack: stack,
		Compose: "https://git.example/" + stack, Services: []andon.Service{{Name: stack, Image: stack + ":1", Ports: []string{"80:80"}}}}
}

func drift(path string) andon.Finding {
	return andon.Finding{ID: "docs.drift:" + path, Rule: andon.Drift, Path: path, Changes: []andon.Change{{Field: "Image", Old: "alt:1", New: "neu:2", From: "compose"}}}
}

// openAndon opens a service beside a fake Andon; prompts collects what the AI was sent.
func openAndon(t *testing.T, docs andon.Docs, change func(*config.Config)) (*Service, *fakeAndon, *[]string) {
	t.Helper()
	keyring.MockInit()
	t.Setenv(tokenEnv, andonToken) // not the mock: it takes no reading and writing at once
	f := &fakeAndon{docs: docs}
	srv := httptest.NewServer(f)
	t.Cleanup(srv.Close)

	c := testvault.New(t)
	c.Providers = []config.Provider{{Name: "script", Kind: "script", Model: "script"}}
	c.Provider, c.Andon.URL = "script", srv.URL
	if change != nil {
		change(c)
	}
	prompts := &[]string{}
	s, err := Open(c, Options{DataDir: t.TempDir(), Lang: "de", Providers: func(p config.Provider) (llm.Provider, error) {
		return cloud{llm.NewScript(p.Name, func(_ context.Context, req llm.Request, call llm.CallFunc) (string, error) {
			*prompts = append(*prompts, req.Prompt)
			call("ask_user", map[string]string{"question": "Welche Notiz?"})
			return "ok", nil
		})}, nil
	}})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(s.Close)
	return s, f, prompts
}

// cloud is a script that counts as a provider outside this machine.
type cloud struct{ llm.Provider }

func (cloud) Local() bool { return false }

func ids(fv FindingsView) []string {
	var out []string
	for _, f := range fv.Findings {
		if f.ID != "" {
			out = append(out, f.ID)
		}
	}
	return out
}

func TestAndonFindings(t *testing.T) {
	docs := andon.Docs{Complete: true, Findings: []andon.Finding{missing("kometa"), missing("plex"), drift(nextcloud),
		drift(secretNote), drift("IT/weg.md"), {ID: "x", Rule: "docs.neu"}}}
	s, f, _ := openAndon(t, docs, nil)
	before := home(t, s).Stats.Conformity

	fv, err := s.Findings(true)
	if err != nil {
		t.Fatal(err)
	}
	// Not listed: a note in a blocked folder, one that is gone, an unknown rule.
	if got := ids(fv); !slices.Equal(got, []string{"docs.missing:regis/kometa", "docs.missing:regis/plex", "docs.drift:" + nextcloud}) {
		t.Errorf("findings %v", got)
	}
	if fv.Andon == nil || !fv.Andon.Complete || fv.Andon.Error != "" || fv.Conformity != before {
		t.Errorf("andon %+v, conformity %v → %v", fv.Andon, before, fv.Conformity)
	}
	last := fv.Summary[len(fv.Summary)-2]
	if last.Rule != andon.Missing || last.Count != 2 || len(last.Paths) != 0 || fv.Titles[andon.Missing] != "Dienst ohne Notiz" {
		t.Errorf("summary %+v", last)
	}

	// The next page view does not ask again. The first one may still be asking.
	for busy := true; busy; time.Sleep(time.Millisecond) {
		s.docs.mu.Lock()
		busy = s.docs.fetching
		s.docs.mu.Unlock()
	}
	f.mu.Lock()
	calls := f.calls
	f.mu.Unlock()
	home(t, s)
	if s.docs.fetching || f.calls != calls {
		t.Error("asked again right away")
	}
}

// Only a complete answer says that a finding is fixed.
func TestAndonKeepsFindings(t *testing.T) {
	s, f, _ := openAndon(t, andon.Docs{Complete: true, Findings: []andon.Finding{missing("kometa"), missing("plex")}}, nil)
	_, _ = s.Findings(true)

	f.set(true, andon.Docs{})
	if fv, _ := s.Findings(true); len(ids(fv)) != 2 || !strings.Contains(fv.Andon.Error, "502") {
		t.Errorf("down: %v %+v", ids(fv), fv.Andon)
	}
	f.set(false, andon.Docs{Complete: false, Findings: []andon.Finding{missing("plex")}})
	if fv, _ := s.Findings(true); len(ids(fv)) != 2 || fv.Andon.Complete {
		t.Errorf("incomplete: %v %+v", ids(fv), fv.Andon)
	}
	f.set(false, andon.Docs{Complete: true, Findings: []andon.Finding{missing("plex")}})
	if fv, _ := s.Findings(true); !slices.Equal(ids(fv), []string{"docs.missing:regis/plex"}) {
		t.Errorf("complete: %v", ids(fv))
	}

	t.Setenv(tokenEnv, "")
	if fv, _ := s.Findings(true); !strings.Contains(fv.Andon.Error, "hansei key set andon") {
		t.Errorf("no key: %q", fv.Andon.Error)
	}
}

// A batch takes as many findings as it may have files and claims them; the next takes the rest.
func TestAndonBatchClaims(t *testing.T) {
	s, _, prompts := openAndon(t, andon.Docs{Complete: true, Findings: []andon.Finding{missing("a"), missing("b"), missing("c")}},
		func(c *config.Config) { c.MaxBatchFiles = 2 })
	for i, want := range []string{"- regis/a | https://git.example/a | a (a:1, 80:80)\n- regis/b", "- regis/c"} {
		sum, err := s.FromFinding(andon.Missing, "")
		if err != nil {
			t.Fatal(err)
		}
		wait(t, s, sum.ID)
		if !strings.Contains((*prompts)[i], want) {
			t.Errorf("prompt %d: %s", i, (*prompts)[i])
		}
	}
	if got, _ := s.store.Claims(); len(got) != 3 {
		t.Errorf("claimed %v", got)
	}
	if _, err := s.FromFinding(andon.Missing, ""); err == nil {
		t.Error("a batch without findings")
	}
	if _, err := s.FromFinding(andon.Unknown, ""); err == nil || !strings.Contains(err.Error(), "Compose-Repo") {
		t.Errorf("unknown stack: %v", err)
	}
}

// Frontmatter of a note for local models only does not reach another one.
func TestAndonLocalOnly(t *testing.T) {
	s, _, prompts := openAndon(t, andon.Docs{Complete: true, Findings: []andon.Finding{drift(nextcloud)}},
		func(c *config.Config) { c.LocalOnly = []string{"IT/Dienste"} })
	if _, err := s.FromFinding(andon.Drift, ""); err == nil || !strings.Contains(err.Error(), "nur lokal bearbeitet") || len(*prompts) != 0 {
		t.Errorf("sent: %v %v", err, *prompts)
	}
}

// Two pages load at once; neither may write into the other's list.
func TestAndonParallel(t *testing.T) {
	s, _, _ := openAndon(t, andon.Docs{Complete: true, Findings: []andon.Finding{missing("kometa")}}, nil)
	_, _ = s.Findings(true)
	var wg sync.WaitGroup
	for range 8 {
		wg.Go(func() {
			fv, _ := s.Findings(false)
			_, _ = json.Marshal(fv)
		})
	}
	wg.Wait()
}

// The AI gets every difference in full, also when the row on the page is cut.
func TestAndonPromptIsWhole(t *testing.T) {
	d := drift(nextcloud)
	for i := range 4 {
		d.Changes = append(d.Changes, andon.Change{Field: "Image", Old: "alt", New: strings.Repeat("x", 90) + ":" + strconv.Itoa(i), From: "compose"})
	}
	s, _, prompts := openAndon(t, andon.Docs{Complete: true, Findings: []andon.Finding{d}}, nil)
	sum, err := s.FromFinding(andon.Drift, "")
	if err != nil {
		t.Fatal(err)
	}
	wait(t, s, sum.ID)
	if !strings.Contains((*prompts)[0], "x:3 (compose)") {
		t.Errorf("prompt is cut: %s", (*prompts)[0])
	}
}

// Without an answer there is a reason, not "nothing to do"; own rules do not ask Andon.
func TestAndonDownForBatch(t *testing.T) {
	s, f, _ := openAndon(t, andon.Docs{}, nil)
	f.set(true, andon.Docs{})
	if _, err := s.FromFinding(andon.Drift, ""); err == nil || !strings.Contains(err.Error(), "502") {
		t.Errorf("down: %v", err)
	}
	f.mu.Lock()
	calls := f.calls
	f.mu.Unlock()
	if _, err := s.FromFinding("codename", ""); err != nil {
		t.Fatal(err)
	}
	f.mu.Lock()
	defer f.mu.Unlock()
	if f.calls != calls {
		t.Error("asked Andon for an own rule")
	}
}

// A new key counts at once, not after ten minutes.
func TestAndonNewKeyAsksAgain(t *testing.T) {
	s, _, _ := openAndon(t, andon.Docs{Complete: true, Findings: []andon.Finding{missing("kometa")}}, nil)
	t.Setenv(tokenEnv, "")
	_, _ = s.Findings(true)
	if err := s.SetKey(config.AndonKey, andonToken); err != nil {
		t.Fatal(err)
	}
	for end := time.Now().Add(5 * time.Second); time.Now().Before(end); time.Sleep(5 * time.Millisecond) {
		if fv, _ := s.Findings(false); len(ids(fv)) == 1 {
			return
		}
	}
	t.Error("still without findings")
}

// What an earlier batch had goes to the end, the oldest first: each finding gets its turn.
func TestAndonTakesTurns(t *testing.T) {
	var docs andon.Docs
	for _, stack := range []string{"a", "b", "c", "d", "e"} {
		docs.Findings = append(docs.Findings, missing(stack))
	}
	docs.Complete = true
	s, _, _ := openAndon(t, docs, func(c *config.Config) { c.MaxBatchFiles = 2 })
	var got []string
	for range 5 {
		sum, err := s.FromFinding(andon.Missing, "")
		if err != nil {
			t.Fatal(err)
		}
		wait(t, s, sum.ID)
		b, _ := s.store.Get(sum.ID)
		turn := ""
		for _, id := range b.Claims {
			turn += strings.TrimPrefix(id, "docs.missing:regis/")
		}
		got = append(got, turn)
		if err := s.Discard(sum.ID); err != nil {
			t.Fatal(err)
		}
	}
	if want := []string{"ab", "cd", "ea", "bc", "da"}; !slices.Equal(got, want) {
		t.Errorf("turns %v, want %v", got, want)
	}
}

// The nightly command is the only visitor: a note from today counts all the same.
func TestAndonSeesNewNote(t *testing.T) {
	const rel = "IT/Dienste/Nebelhorn/Neu.md"
	s, _, _ := openAndon(t, andon.Docs{Complete: true, Findings: []andon.Finding{drift(rel)}}, nil)
	if err := os.WriteFile(filepath.Join(s.cfg.Vault, rel), []byte("# Neu\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	if _, err := s.FromFinding(andon.Drift, ""); err != nil {
		t.Error(err)
	}
}
