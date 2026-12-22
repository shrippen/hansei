package service

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"slices"
	"strings"
	"sync"
	"testing"

	"github.com/zalando/go-keyring"

	"git.arianw.de/shrippen/hansei/core/andon"
	"git.arianw.de/shrippen/hansei/core/config"
	"git.arianw.de/shrippen/hansei/core/llm"
	"git.arianw.de/shrippen/hansei/core/testvault"
)

const (
	andonToken = "lese-token"
	secretNote = "Tagebuch/2026-09-20.md" // in a blocked folder
)

// fakeAndon answers /api/docs with docs and fails when down.
type fakeAndon struct {
	mu    sync.Mutex
	docs  andon.Docs
	down  bool
	calls int
}

func (f *fakeAndon) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	f.mu.Lock()
	defer f.mu.Unlock()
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
	if err := s.SetKey(config.AndonKey, andonToken); err != nil {
		t.Fatal(err)
	}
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

	// The next page view does not ask again.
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

	if err := s.SetKey(config.AndonKey, ""); err != nil {
		t.Fatal(err)
	}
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
	if got := s.claimed(); len(got) != 3 {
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
	if _, err := s.FromFinding(andon.Drift, ""); err == nil || len(*prompts) != 0 {
		t.Errorf("sent: %v %v", err, *prompts)
	}
}
