package tui

import (
	"os"
	"path/filepath"
	"strings"
	"testing"

	tea "github.com/charmbracelet/bubbletea"

	"git.arianw.de/shrippen/hansei/core/service"
	"git.arianw.de/shrippen/hansei/core/testvault"
)

// A decision that cannot be saved shows in the footer and stays on the batch.
func TestFailedSaveIsShown(t *testing.T) {
	dir := t.TempDir()
	svc, err := service.Open(testvault.New(t), service.Options{DataDir: dir, Lang: "de"})
	if err != nil {
		t.Fatal(err)
	}
	defer svc.Close()
	if _, err := svc.FromFinding("codename", ""); err != nil {
		t.Fatal(err)
	}
	m := New(svc, "de", "kante")
	m.Update(tea.WindowSizeMsg{Width: 200, Height: 40})
	run(m, tea.Batch(m.loadStatus(), m.loadBatches()))
	m.screen = scrReview

	// A file takes the place of the batch folder: nothing can be saved any more.
	batches := filepath.Join(dir, "batches")
	if err := os.RemoveAll(batches); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(batches, nil, 0o600); err != nil {
		t.Fatal(err)
	}
	run(m, m.onKey(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("a")}))
	if !strings.Contains(m.err, "nicht gespeichert") {
		t.Errorf("footer: %q", m.err)
	}
	m.err = ""
	run(m, m.loadBatch(m.batchID))
	if out := render(t, m, "unsaved"); !strings.Contains(out, "nicht gespeichert") {
		t.Errorf("review screen does not say the batch is unsaved:\n%s", out)
	}
}

// Errors of runs in the background arrive as events, a lost daemon as a closed channel.
func TestBackgroundErrorsAreShown(t *testing.T) {
	m := New(nil, "de", "kante")
	m.onEvent(service.Event{Kind: service.EventError, Text: "nicht gespeichert"})
	if m.err != "nicht gespeichert" {
		t.Errorf("event: %q", m.err)
	}
	ch := make(chan service.Event)
	close(ch)
	m.events = ch
	run(m, m.waitEvent())
	if !strings.Contains(m.err, "Verbindung") {
		t.Errorf("lost daemon: %q", m.err)
	}
}

// A long error must not push the diff out of a small window or crash the terminal.
func TestLongErrorFitsSmallWindow(t *testing.T) {
	svc, err := service.Open(testvault.New(t), service.Options{DataDir: t.TempDir(), Lang: "de"})
	if err != nil {
		t.Fatal(err)
	}
	defer svc.Close()
	if _, err := svc.FromFinding("codename", ""); err != nil {
		t.Fatal(err)
	}
	m := New(svc, "de", "kante")
	m.Update(tea.WindowSizeMsg{Width: 80, Height: 24})
	run(m, tea.Batch(m.loadStatus(), m.loadBatches()))
	m.screen = scrReview
	run(m, m.pickBatch())
	m.batch.Error = strings.Repeat("Serverantwort ", 150)

	if out := render(t, m, "long-error"); !strings.Contains(out, "Nebelhorn") {
		t.Errorf("no diff below the error:\n%s", out)
	}
	for h := 1; h <= 24; h++ {
		m.Update(tea.WindowSizeMsg{Width: 80, Height: h})
		m.View()
	}
}

// Andon's findings arrive after the first page; the vault event brings them in.
func TestVaultEventReloads(t *testing.T) {
	m := openReview(t)
	run(m, tea.Batch(m.loadHome(), m.loadFindings()))
	m.home, m.findings = service.HomeView{}, &service.FindingsView{}
	run(m, m.onEvent(service.Event{Kind: service.EventVault}))
	if len(m.home.Findings) == 0 || len(m.findings.Findings) == 0 {
		t.Errorf("home %d, findings %d", len(m.home.Findings), len(m.findings.Findings))
	}
}
