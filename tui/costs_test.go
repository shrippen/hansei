package tui

import (
	"errors"
	"strings"
	"testing"

	tea "github.com/charmbracelet/bubbletea"

	"git.arianw.de/shrippen/hansei/core/service"
	"git.arianw.de/shrippen/hansei/core/stats"
)

// The start page names sum, limit and what the bars mean; without costs there is no section.
func TestCostLines(t *testing.T) {
	m := New(nil, "de", "kante")
	m.w, m.h, m.screen = 100, 40, scrStart
	if out := render(t, m, "nocosts"); strings.Contains(out, "KI-KOSTEN") {
		t.Errorf("section without costs:\n%s", out)
	}

	m.home = service.HomeView{MonthLimit: 5, Costs: []stats.MonthCost{{Currency: "EUR", Sum: 5.5, Days: []float64{1.5, 0, 4}}}}
	out := render(t, m, "costs")
	for _, want := range []string{"KI-KOSTEN DIESEN MONAT", "5.50 EUR von 5.00 EUR", "Grenze erreicht", "1. ▃▁█ 3.", "je Tag, höchstens 4.00 EUR"} {
		if !strings.Contains(out, want) {
			t.Errorf("no %q in:\n%s", want, out)
		}
	}
}

// Enter on the last row edits the limit; a comma is fine, text is not.
func TestEditMonthLimit(t *testing.T) {
	m := openReview(t)
	m.screen = scrSettings
	run(m, m.loadSettings())
	for range m.settingsRows() {
		run(m, m.onSettingsKey("j"))
	}
	for _, c := range []struct {
		text string
		want float64
	}{{"12,5", 12.5}, {"viel", 12.5}, {"nan", 12.5}, {"inf", 12.5}, {"-3", 12.5}, {"0", 0}} {
		run(m, m.onSettingsKey("enter"))
		m.input.SetValue(c.text)
		run(m, m.submitInput())
		if s, _ := m.api.Settings(); s.MonthLimit != c.want {
			t.Errorf("%q: limit %v, want %v", c.text, s.MonthLimit, c.want)
		}
	}
}

// A refused task comes back when the task screen opens again.
func TestRefusedTaskKeepsText(t *testing.T) {
	m := openReview(t)
	run(m, m.openTask())
	m.task.SetValue("Alte Namen ersetzen")
	m.scopeSel["fehlt"] = true
	m.status.Scopes = []string{"fehlt"} // not an allowed folder: refused before any run
	run(m, m.onTaskKey(tea.KeyMsg{Type: tea.KeyCtrlS}))
	run(m, m.openTask())
	if got := m.task.Value(); got != "Alte Namen ersetzen" {
		t.Errorf("text %q", got)
	}
}

// Refused feedback waits there, too: a batch that may not go out any more asks for a new task.
func TestRefusedFeedbackKeepsText(t *testing.T) {
	m := openReview(t)
	m.openInput(inputFeedback)
	m.input.SetValue("Bitte kürzer")
	m.batchID = "fehlt" // refused before any run
	run(m, m.submitInput())
	run(m, m.openTask())
	if got := m.task.Value(); got != "Bitte kürzer" {
		t.Errorf("text %q", got)
	}
}

// A second refusal adds to the text that waits, one without text leaves it.
func TestRefusedTextsAddUp(t *testing.T) {
	m := openReview(t)
	for _, text := range []string{"Alte Namen ersetzen", "Bitte kürzer", ""} {
		m.onError(refusedTask{errors.New("refused"), text})
	}
	run(m, m.openTask())
	if got := m.task.Value(); got != "Alte Namen ersetzen\n\nBitte kürzer" {
		t.Errorf("text %q", got)
	}
}
