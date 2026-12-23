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
)

const (
	newNote      = "IT/Dienste/Regis/Kometa.md"
	templateNote = "IT/Vorlagen/Dienst.md"
	templateText = "---\nGerät: \nCompose: \n---\n# {{title}}\n\n## Fallen\n\n## Restore\n\nToken: geheim-4711-abcd\n"
)

// writeNote adds a note to the vault before the service opens.
func writeNote(t *testing.T, root, rel, text string) {
	t.Helper()
	full := filepath.Join(root, filepath.FromSlash(rel))
	if err := os.MkdirAll(filepath.Dir(full), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(full, []byte(text), 0o600); err != nil {
		t.Fatal(err)
	}
}

// A service without a note becomes a batch with a new file and a question. The file is
// written only when it is accepted.
func TestNewServiceNote(t *testing.T) {
	s, _, _ := openAndon(t, andon.Docs{Complete: true, Findings: []andon.Finding{missing("kometa")}}, func(c *config.Config) {
		writeNote(t, c.Vault, templateNote, templateText)
		c.Andon.Template = templateNote
	})
	prompt := ""
	content := "---\nGerät: \"[[Regis]]\"\nCompose: https://git.example/kometa\n---\n# Kometa\n\n## Fallen\n\n## Restore\n"
	s.opts.Providers = func(p config.Provider) (llm.Provider, error) {
		return cloud{llm.NewScript(p.Name, func(_ context.Context, req llm.Request, call llm.CallFunc) (string, error) {
			prompt = req.Prompt
			call("propose_edit", map[string]any{"path": newNote, "content": content, "summary": "neu"})
			call("ask_user", map[string]string{"question": "Kometa: Fallen und Restore?"})
			return "ok", nil
		})}, nil
	}

	sum, err := s.FromFinding(andon.Missing, "")
	if err != nil {
		t.Fatal(err)
	}
	wait(t, s, sum.ID)
	for _, want := range []string{"- regis/kometa | https://git.example/kometa | kometa (kometa:1, 80:80)", templateNote, "# {{title}}", "ask_user"} {
		if !strings.Contains(prompt, want) {
			t.Errorf("prompt misses %q:\n%s", want, prompt)
		}
	}
	if strings.Contains(prompt, "geheim-4711-abcd") {
		t.Error("the template's secret went to the AI")
	}

	v, err := s.Batch(sum.ID)
	if err != nil {
		t.Fatal(err)
	}
	if len(v.Files) != 1 || v.Files[0].Path != newNote || !v.Files[0].New || v.Column != "feedback" {
		t.Fatalf("batch %+v", v)
	}
	full := filepath.Join(s.cfg.Vault, filepath.FromSlash(newNote))
	if _, err := os.Stat(full); !os.IsNotExist(err) {
		t.Fatalf("written before it was accepted: %v", err)
	}
	if _, err := s.DecideFile(sum.ID, newNote, "accepted"); err != nil {
		t.Fatal(err)
	}
	if got, _ := os.ReadFile(full); string(got) != content {
		t.Errorf("note %q", got)
	}
}

// A template Hansei may not use stops the batch instead of being skipped.
func TestServiceTemplate(t *testing.T) {
	docs := andon.Docs{Complete: true, Findings: []andon.Finding{missing("kometa")}}
	for _, c := range []struct {
		name, template, want string
		localOnly            []string
	}{
		{"none", "", "vorhandene Dienstnotiz", nil},
		{"gone", "IT/Vorlagen/Weg.md", "nicht lesbar", nil},
		{"blocked", secretNote, "nicht lesbar", nil},
		{"local", templateNote, "lokales Modell", []string{"IT/Vorlagen"}},
	} {
		t.Run(c.name, func(t *testing.T) {
			s, _, prompts := openAndon(t, docs, func(cfg *config.Config) {
				writeNote(t, cfg.Vault, templateNote, templateText)
				cfg.Andon.Template, cfg.LocalOnly = c.template, c.localOnly
			})
			sum, err := s.FromFinding(andon.Missing, "")
			if c.template != "" {
				if err == nil || !strings.Contains(err.Error(), c.want) || len(*prompts) != 0 {
					t.Errorf("%v, prompts %v", err, *prompts)
				}
				return
			}
			if err != nil {
				t.Fatal(err)
			}
			wait(t, s, sum.ID)
			if !strings.Contains((*prompts)[0], c.want) {
				t.Errorf("%s", (*prompts)[0])
			}
		})
	}
}
