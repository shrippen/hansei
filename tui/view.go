package tui

import (
	"fmt"
	"sort"
	"strings"
	"time"

	"github.com/charmbracelet/lipgloss"
)

const (
	headerLines = 1
	footerLines = 2
)

// View draws the screen.
func (m *Model) View() string {
	if m.w == 0 {
		return ""
	}
	m.hits = m.hits[:0]
	var body string
	switch {
	case m.help:
		body = m.viewHelp()
	case m.compare != nil:
		body = m.viewCompare()
	case m.done != nil:
		body = m.viewDone()
	default:
		switch m.screen {
		case scrStart:
			body = m.viewStart()
		case scrReview:
			body = m.viewReview()
		case scrBoard:
			body = m.viewBoard()
		case scrJournal:
			body = m.viewJournal()
		case scrSettings:
			body = m.viewSettings()
		case scrTask:
			body = m.viewTask()
		}
	}
	body = fit(body, m.w, m.bodyHeight())
	return lipgloss.JoinVertical(lipgloss.Left, m.viewHeader(), body, m.viewFooter())
}

func (m *Model) bodyHeight() int { return max(3, m.h-headerLines-footerLines) }

// fit pads or cuts a block to exactly w×h cells.
func fit(s string, w, h int) string {
	lines := strings.Split(s, "\n")
	if len(lines) > h {
		lines = lines[:h]
	}
	for i, l := range lines {
		if lipgloss.Width(l) > w {
			lines[i] = trunc(stripToWidth(l, w), w)
			continue
		}
		lines[i] = pad(l, w)
	}
	for len(lines) < h {
		lines = append(lines, strings.Repeat(" ", w))
	}
	return strings.Join(lines, "\n")
}

// stripToWidth cuts a styled line to width cells, keeping styles.
func stripToWidth(s string, w int) string {
	return lipgloss.NewStyle().MaxWidth(w).Render(s)
}

func (m *Model) viewHeader() string {
	tabs := []struct {
		s   screen
		key string
	}{{scrReview, "tab.review"}, {scrBoard, "tab.board"}, {scrStart, "tab.start"}, {scrJournal, "tab.journal"}, {scrSettings, "tab.settings"}}
	out := m.st.bar.Render(" HANSEI ") + " "
	for _, t := range tabs {
		label := " " + m.t(t.key) + " "
		if m.screen == t.s || (m.screen == scrTask && t.s == m.back) {
			out += m.st.strong.Underline(true).Render(label)
			continue
		}
		out += m.st.dim.Render(label)
	}
	right := m.providerLine()
	if m.status.Demo {
		right = "DEMO · " + right
	}
	room := m.w - lipgloss.Width(out) - 2
	if room < 8 {
		return stripToWidth(out, m.w)
	}
	right = trunc(right, room)
	gap := m.w - lipgloss.Width(out) - lipgloss.Width(right) - 1
	return out + strings.Repeat(" ", max(1, gap)) + m.st.dim.Render(right)
}

func (m *Model) providerLine() string {
	for _, p := range m.status.Providers {
		if !p.Default {
			continue
		}
		line := p.Name + " · " + p.Model
		if m.batch != nil && m.screen == scrReview && m.usageOf(m.batch).In+m.usageOf(m.batch).Out > 0 {
			u := m.usageOf(m.batch)
			line += " · " + m.t("cost", (u.In+u.Out+500)/1000)
			if u.Cost > 0 {
				line += fmt.Sprintf(" · %.2f %s", u.Cost, p.Currency)
			}
		}
		return line
	}
	return ""
}

func (m *Model) viewFooter() string {
	var top string
	switch {
	case m.inKind != inputNone:
		top = m.viewInput()
	case m.err != "":
		top = m.st.chipFail.Render("✗ " + m.err)
	case m.toast != "" && time.Now().Before(m.toastUntil):
		top = m.st.chipOK.Render("✓ " + m.toast)
	case m.reveal:
		top = m.st.chipWarn.Render("⚠ " + m.t("revealOn"))
	case m.screen == scrStart && m.home.Update != nil:
		top = m.st.key.Render(m.t("updateHint", m.home.Update.Version, m.home.Update.URL))
	}
	keys := ""
	switch {
	case m.inKind == inputReason:
		keys = m.t("keys.reason")
	case m.inKind != inputNone:
		keys = m.t("keys.input")
	default:
		keys = map[screen]string{scrReview: "keys.review", scrBoard: "keys.board", scrStart: "keys.start",
			scrJournal: "keys.journal", scrSettings: "keys.settings", scrTask: "keys.task"}[m.screen]
		keys = m.t(keys)
	}
	return pad(trunc(top, m.w), m.w) + "\n" + m.st.dim.Render(trunc(keys, m.w))
}

func (m *Model) viewHelp() string {
	// The current screen's keys first, then the rest, each group with its title.
	groups := []struct{ title, keys string }{
		{"help.review", "keys.review"}, {"help.board", "keys.board"}, {"help.start", "keys.start"},
		{"help.journal", "keys.journal"}, {"help.settings", "keys.settings"}, {"help.task", "keys.task"},
		{"help.input", "keys.input"}, {"help.reason", "keys.reason"}, {"help.global", "keys.global"},
	}
	current := map[screen]string{scrReview: "keys.review", scrBoard: "keys.board", scrStart: "keys.start",
		scrJournal: "keys.journal", scrSettings: "keys.settings", scrTask: "keys.task"}[m.screen]
	sort.SliceStable(groups, func(i, j int) bool { return groups[i].keys == current && groups[j].keys != current })
	lines := []string{m.st.title.Render(m.t("help")) + m.st.dim.Render("  (Esc)"), ""}
	for _, g := range groups {
		lines = append(lines, m.st.key.Render(strings.ToUpper(m.t(g.title))))
		for _, part := range strings.Split(m.t(g.keys), " · ") {
			k, v, _ := strings.Cut(part, " ")
			lines = append(lines, "  "+m.st.strong.Render(fmt.Sprintf("%-9s", k))+" "+m.st.base.Render(v))
		}
		lines = append(lines, "")
	}
	return columns(lines, m.w, m.bodyHeight())
}

// columns flows lines into as many columns as needed.
func columns(lines []string, w, h int) string {
	if len(lines) <= h {
		return strings.Join(lines, "\n")
	}
	n := (len(lines) + h - 1) / h
	cw := w / n
	var cols []string
	for i := 0; i < n; i++ {
		part := lines[i*h : min(len(lines), (i+1)*h)]
		cols = append(cols, fit(strings.Join(part, "\n"), cw, h))
	}
	return lipgloss.JoinHorizontal(lipgloss.Top, cols...)
}
