package tui

import (
	"strings"
	"testing"

	tea "github.com/charmbracelet/bubbletea"

	"git.arianw.de/shrippen/hansei/core/batch"
	"git.arianw.de/shrippen/hansei/core/service"
	"git.arianw.de/shrippen/hansei/core/testvault"
)

// openReview shows the review screen with one batch of a check.
func openReview(t *testing.T) *Model {
	t.Helper()
	svc, err := service.Open(testvault.New(t), service.Options{DataDir: t.TempDir(), Lang: "de"})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(svc.Close)
	if _, err := svc.FromFinding("codename", ""); err != nil {
		t.Fatal(err)
	}
	m := New(svc, "de", "kante")
	m.Update(tea.WindowSizeMsg{Width: 200, Height: 50})
	run(m, tea.Batch(m.loadStatus(), m.loadBatches()))
	m.screen = scrReview
	run(m, m.pickBatch())
	return m
}

// A reason chosen in the KDE app shows with its own name, never as another one or as its key.
func TestReasonNames(t *testing.T) {
	m := openReview(t)
	for code, want := range map[string]string{"unneeded": "[Unnötig]", "style": "[Stil]", "question": "[Rückfrage]", "gone": ""} {
		m.batch.Thread = []batch.Message{{Role: batch.AuthorUser, Text: "Borg.", Quick: code}}
		out := render(t, m, "reason-"+code)
		if !strings.Contains(out, want) || strings.Contains(out, code) || strings.Contains(out, "[Fakt falsch]") {
			t.Errorf("%s: want %q in\n%s", code, want, out)
		}
	}
}

// The digits follow the list that is on screen: another one for rejecting than for feedback.
func TestReasonKeys(t *testing.T) {
	m := openReview(t)
	digit := func(d string) { m.onInputKey(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune(d)}) }

	m.openInput(inputReason)
	if out := render(t, m, "reject-reasons"); !strings.Contains(out, "2 Unnötig") || strings.Contains(out, "Rückfrage") {
		t.Errorf("reject:\n%s", out)
	}
	digit("2")
	if m.quick != "unneeded" {
		t.Errorf("reject 2 = %q", m.quick)
	}
	digit("2")
	if m.quick != "" {
		t.Errorf("chosen again: %q", m.quick)
	}

	m.openInput(inputFeedback)
	if out := render(t, m, "feedback-reasons"); !strings.Contains(out, "4 Rückfrage") {
		t.Errorf("feedback:\n%s", out)
	}
	digit("9")
	if m.quick != "" || m.input.Value() != "9" {
		t.Errorf("9 is no reason but text: %q, %q", m.quick, m.input.Value())
	}
	m.openInput(inputSetting)
	digit("1")
	if m.quick != "" {
		t.Errorf("a setting took a reason: %q", m.quick)
	}
}
