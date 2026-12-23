package agent

import (
	"context"
	"strings"
	"testing"
	"time"

	"git.arianw.de/shrippen/hansei/core/batch"
	"git.arianw.de/shrippen/hansei/core/config"
	"git.arianw.de/shrippen/hansei/core/llm"
	"git.arianw.de/shrippen/hansei/core/testvault"
	"git.arianw.de/shrippen/hansei/core/vault"
)

// A secret typed into the task must not reach the model.
func TestTaskTextIsRedacted(t *testing.T) {
	c := testvault.New(t)
	v, _ := vault.Open(c)
	_ = v.Scan()
	var seen string
	prov := llm.NewScript("s", func(_ context.Context, req llm.Request, call llm.CallFunc) (string, error) {
		seen = req.Prompt + req.System
		call("ask_user", map[string]string{"question": "?"})
		return "", nil
	})
	_, err := Create(context.Background(), Env{Vault: v, Config: c, Provider: prov, Now: time.Now()}, "Setze Passwort: Geheim-12345 überall ein", nil)
	if err != nil {
		t.Fatal(err)
	}
	if strings.Contains(seen, "Geheim-12345") {
		t.Error("secret from the task text reached the model")
	}
}

// Notes in local-only folders stay away from external providers.
func TestLocalOnly(t *testing.T) {
	c := testvault.New(t)
	c.LocalOnly = []string{"IT/Anleitungen"}
	v, _ := vault.Open(c)
	_ = v.Scan()
	external := llm.NewScript("ext", nil)
	r := newRun(Env{Vault: v, Config: c, Provider: externalProvider{external}}, nil, nil)
	if _, err := r.readNote(context.Background(), []byte(`{"path":"IT/Anleitungen/Restore.md"}`)); err == nil {
		t.Error("external provider read a local-only note")
	}
	if _, err := r.readNote(context.Background(), []byte(`{"path":"IT/Geräte/Nebelhorn.md"}`)); err != nil {
		t.Errorf("normal note: %v", err)
	}
	// No hit says that something was left out, but not whether it matched.
	for _, word := range []string{"Restore", "gibtesnicht"} {
		if out, _ := r.search(context.Background(), []byte(`{"query":"`+word+`"}`)); !strings.Contains(out, "were not searched") {
			t.Errorf("%s: %q", word, out)
		}
	}
}

type externalProvider struct{ llm.Provider }

func (externalProvider) Local() bool { return false }

// Notes too large to show in full must not be edited: the model would drop the missing tail.
func TestHugeNoteIsNotEditable(t *testing.T) {
	c := testvault.New(t)
	v, _ := vault.Open(c)
	_ = v.Scan()
	if err := v.Write("IT/Groß.md", strings.Repeat("Zeile mit Text\n", 20000)); err != nil {
		t.Fatal(err)
	}
	r := newRun(Env{Vault: v, Config: c, Provider: llm.NewScript("s", nil)}, nil, nil)
	if _, err := r.readNote(context.Background(), []byte(`{"path":"IT/Groß.md"}`)); err == nil {
		t.Error("huge note was handed to the model for editing")
	}
}

// A folder set to local models only, or blocked, after the batch was made: its text stays here
// and the rest of the batch can still be revised.
func TestReviseWithheld(t *testing.T) {
	const folder = "IT/Anleitungen"
	for _, status := range []batch.FileStatus{batch.FileOpen, batch.FileApplied} {
		reviseWithheld(t, status, func(c *config.Config) { c.LocalOnly = []string{folder} })
		reviseWithheld(t, status, func(c *config.Config) { c.Block = append(c.Block, folder) })
	}
}

func reviseWithheld(t *testing.T, status batch.FileStatus, setup func(*config.Config)) {
	t.Helper()
	const rel = "IT/Anleitungen/Restore.md"
	c := testvault.New(t)
	setup(c)
	v, _ := vault.Open(c)
	_ = v.Scan()
	seen := ""
	prov := externalProvider{llm.NewScript("ext", func(_ context.Context, req llm.Request, call llm.CallFunc) (string, error) {
		out, _ := call("read_proposal", map[string]any{"path": rel})
		seen = req.Prompt + out
		return "ok", nil
	})}
	b := &batch.Batch{Files: []*batch.File{{Path: rel, Status: status, Base: "alt", Versions: []batch.Version{{Content: "privater Text"}}}}}
	if _, err := Revise(context.Background(), Env{Vault: v, Config: c, Provider: prov, Now: time.Now()}, b, batch.Message{Text: "kürzer"}); err != nil {
		t.Errorf("%s: %v", status, err)
	}
	if strings.Contains(seen, "privater Text") || !strings.Contains(seen, rel) {
		t.Errorf("prompt: %s", seen)
	}
}

// A rule note for local models only does not go to another provider.
func TestRulebookLocalOnly(t *testing.T) {
	const rule = "Leuchtturm-Namen"
	c := testvault.New(t)
	c.LocalOnly = []string{"IT/Design.md"}
	v, _ := vault.Open(c)
	_ = v.Scan()
	seen := ""
	script := llm.NewScript("s", func(_ context.Context, req llm.Request, call llm.CallFunc) (string, error) {
		call("ask_user", map[string]string{"question": "?"})
		seen = req.System
		return "ok", nil
	})
	for _, prov := range []llm.Provider{script, externalProvider{script}} {
		if _, err := Create(context.Background(), Env{Vault: v, Config: c, Provider: prov, Now: time.Now()}, "x", nil); err != nil {
			t.Fatal(err)
		}
		if strings.Contains(seen, rule) != prov.Local() || !strings.Contains(seen, "agent.md") {
			t.Errorf("local %v: %s", prov.Local(), seen)
		}
	}
}
