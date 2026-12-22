package tui

import (
	"fmt"
	"path"
	"slices"
	"strings"
	"time"

	tea "github.com/charmbracelet/bubbletea"
	"github.com/charmbracelet/lipgloss"

	"git.arianw.de/shrippen/hansei/core/service"
)

// The start screen: conformity, waiting batches and the findings of the checks.

const (
	findingsShown = 8
	waitingShown  = 3
	minutesPerDay = 24 * 60
	sparkRunes    = "▁▂▃▄▅▆▇█"
	findingBar    = 20  // cells of a findings bar
	wideStart     = 120 // columns from which the start page spells out its actions
	percent       = 100
)

func (m *Model) onStartKey(key string) tea.Cmd {
	switch key {
	case "j", "down":
		m.row = clamp(m.row+1, 0, len(m.home.Findings)-1)
	case "k", "up":
		m.row = clamp(m.row-1, 0, len(m.home.Findings)-1)
	case "u":
		if m.home.Update != nil {
			return m.dismissUpdate()
		}
	case " ", "l", "right":
		// Show the findings of this check below its row.
		if m.row < len(m.home.Findings) {
			rule := string(m.home.Findings[m.row].Rule)
			if m.expanded == rule {
				m.expanded = ""
				return nil
			}
			m.expanded = rule
			return m.loadFindings()
		}
	case "enter", "b":
		if m.row < len(m.home.Findings) {
			rule := string(m.home.Findings[m.row].Rule)
			// A batch from this check is still open: go there instead of making a second one.
			if id := m.home.Open[rule]; id != "" {
				return func() tea.Msg { return openMsg{id: id} }
			}
			return m.fromFinding(rule)
		}
	}
	return nil
}

func (m *Model) fromFinding(rule string) tea.Cmd {
	return func() tea.Msg {
		sum, err := m.api.FromFinding(rule, "")
		if err != nil {
			return errMsg{err}
		}
		return openMsg{id: sum.ID}
	}
}

func (m *Model) dismissUpdate() tea.Cmd {
	version := m.home.Update.Version
	return func() tea.Msg {
		if err := m.api.DismissUpdate(version); err != nil {
			return errMsg{err}
		}
		return m.loadHome()()
	}
}

func (m *Model) loadFindings() tea.Cmd {
	return load(func() (service.FindingsView, error) { return m.api.Findings(false) },
		func(v service.FindingsView) tea.Msg { return findingsMsg(v) })
}

func (m *Model) viewStart() string {
	h := m.home
	w := m.w
	tileW := max(24, (w-4)/3)

	conf := fmt.Sprintf("%d %%", int(h.Stats.Conformity*percent+0.5))
	confSub := ""
	if h.Stats.HasWeekAgo {
		confSub = m.t("thisWeek", int((h.Stats.Conformity-h.Stats.WeekAgo)*percent+0.5))
	}
	tiles := []string{
		m.tile(m.t("conformity"), conf, confSub+"  "+m.spark(h.Stats.Spark), tileW),
		m.tile(m.t("waiting"), fmt.Sprint(h.Waiting), m.n("waitingN", h.Waiting, h.WaitingHunks), tileW),
		m.tile(m.t("streak"), fmt.Sprint(h.Stats.Streak), m.n("streakN", h.Stats.Streak)+" · "+m.t("today", h.Stats.ReviewedToday), tileW),
	}
	var lines []string
	lines = append(lines, lipgloss.JoinHorizontal(lipgloss.Top, tiles[0], " ", tiles[1], " ", tiles[2]), "")
	if waiting := m.waitingLines(w); len(waiting) > 0 {
		lines = append(lines, m.st.label.Render(strings.ToUpper(m.t("waiting")))+m.st.dim.Render("  Tab"))
		lines = append(lines, waiting...)
		lines = append(lines, "")
	}
	if costs := m.costLines(); len(costs) > 0 {
		lines = append(lines, m.st.label.Render(strings.ToUpper(m.t("aiCosts"))))
		lines = append(lines, costs...)
		lines = append(lines, "")
	}
	lines = append(lines, m.st.label.Render(strings.ToUpper(m.t("findings"))))
	if len(h.Findings) == 0 {
		lines = append(lines, m.st.chipOK.Render(m.t("noFindings")))
	}
	maxCount := 1
	for _, f := range h.Findings {
		maxCount = max(maxCount, f.Count)
	}
	barW := min(findingBar, max(8, w/6))
	for i, f := range h.Findings {
		title := h.Titles[string(f.Rule)]
		n := max(1, f.Count*barW/maxCount)
		bar := m.ruleStyle(string(f.Rule)).Render(strings.Repeat("█", n)) + m.st.filler.Render(strings.Repeat("░", barW-n))
		open := "▸ "
		if m.expanded == string(f.Rule) {
			open = "▾ "
		}
		row := open + fmt.Sprintf("%-32s ", trunc(title, 32)) + bar + "  " + m.st.dim.Render(m.countText(f.Count, len(f.Paths)))
		action := m.t("createBatch")
		if h.Open[string(f.Rule)] != "" {
			action = m.t("openBatch")
		}
		if i == m.row {
			hint := m.st.key.Render("⏎ "+action) + m.st.dim.Render("  ␣ "+m.t("details"))
			if w < wideStart {
				hint = m.st.key.Render("⏎")
			}
			row = m.st.key.Render("▌ ") + m.st.strong.Render(row) + "  " + hint
		} else {
			row = "  " + row
		}
		lines = append(lines, row)
		if m.expanded == string(f.Rule) {
			lines = append(lines, m.findingLines(string(f.Rule), w)...)
		}
	}
	foot := []string{m.status.VaultName, strings.Join(m.status.Allowed, ", "), m.n("notes", m.status.Notes)}
	if ago := m.ago(h.Checked); ago != "" {
		foot = append(foot, m.t("checked", ago))
	}
	if h.Andon != nil && h.Andon.Error != "" {
		lines = append(lines, "", m.st.chipWarn.Render(trunc(h.Andon.Error, w)))
	}
	lines = append(lines, "", m.st.dim.Render(strings.Join(nonEmpty(foot...), " · ")))
	return strings.Join(lines, "\n")
}

// tile is a figure with a label; the text below wraps to two lines instead of being cut.
func (m *Model) tile(label, big, sub string, w int) string {
	box := lipgloss.NewStyle().Border(lipgloss.NormalBorder()).BorderForeground(m.st.p.border).Width(w-2).Padding(0, 1)
	// Styled text (the sparkline) must not be split: wrap only what does not fit.
	lines := []string{sub}
	if lipgloss.Width(sub) > w-4 {
		lines = wrap(sub, w-4)
	}
	if len(lines) > 2 {
		lines = append(lines[:1], trunc(strings.Join(lines[1:], " "), w-4))
	}
	for len(lines) < 2 {
		lines = append(lines, "")
	}
	return box.Render(m.st.label.Render(strings.ToUpper(label)) + "\n" + m.st.title.Render(big) + "\n" + m.st.dim.Render(strings.Join(lines, "\n")))
}

// countText: "3 Befunde" or "3 Befunde in 2 Notizen", like the app.
func (m *Model) countText(findings, notes int) string {
	if findings == notes || notes == 0 { // none: stacks without a note
		return m.n("findingsN", findings)
	}
	return m.t("inNotes", m.n("findingsN", findings), m.n("notes", notes))
}

// ruleStyle colours a check by how urgent it is, like the app.
func (m *Model) ruleStyle(rule string) lipgloss.Style {
	switch rule {
	case "secret":
		return m.st.chipFail
	case "codename", "frontmatter":
		return m.st.chipHl
	case "review":
		return m.st.chipInfo
	}
	return m.st.chipWarn
}

func (m *Model) spark(vals []float64) string {
	runes := []rune(sparkRunes)
	var b strings.Builder
	for _, v := range vals {
		i := int(v * float64(len(runes)-1))
		b.WriteRune(runes[clamp(i, 0, len(runes)-1)])
	}
	return m.st.chipOK.Render(b.String())
}

// costLines shows this month's AI costs, a line per currency: the sum, the limit and a bar per
// day between the first and the last day, e.g. "3.20 EUR of 10.00 EUR   1. ▁▁▅ 3.  per day, …".
func (m *Model) costLines() []string {
	var out []string
	for _, c := range m.home.Costs {
		money := func(v float64) string { return fmt.Sprintf("%.2f %s", v, c.Currency) }
		sum := m.st.strong.Render(money(c.Sum))
		if limit := m.home.MonthLimit; limit > 0 {
			sum = m.st.strong.Render(m.t("costOf", money(c.Sum), money(limit)))
			if c.Sum >= limit {
				sum += "  " + m.st.chipFail.Render(m.t("limitReached"))
			}
		}

		line := "  " + sum
		if peak := slices.Max(c.Days); peak > 0 {
			shares := make([]float64, len(c.Days))
			for i, v := range c.Days {
				shares[i] = v / peak
			}
			line += m.st.dim.Render("   1. ") + m.spark(shares) + m.st.dim.Render(fmt.Sprintf(" %d.  ", len(c.Days))+m.t("costPeak", money(peak)))
		}
		out = append(out, line)
	}
	return out
}

// findingLines lists the findings of one rule under its row.
func (m *Model) findingLines(rule string, w int) []string {
	if m.findings == nil {
		return []string{"    " + m.st.dim.Render("…")}
	}
	var out []string
	n := 0
	for _, f := range m.findings.Findings {
		if string(f.Rule) != rule {
			continue
		}
		n++
		if n > findingsShown {
			continue
		}
		where := path.Base(f.Path)
		if f.Path == "" {
			where = f.Detail
			f.Detail = ""
		}
		if f.Line > 0 {
			where += fmt.Sprintf(":%d", f.Line)
		}
		detail := strings.TrimSpace(strings.Join(nonEmpty(f.Detail, f.Excerpt), " · "))
		out = append(out, "    "+m.st.strong.Render(trunc(where, 32))+"  "+m.st.dim.Render(trunc(detail, max(10, w-40))))
	}
	if n > findingsShown {
		out = append(out, "    "+m.st.dim.Render(m.t("more", n-findingsShown)))
	}
	return out
}

func nonEmpty(s ...string) []string {
	var out []string
	for _, x := range s {
		if x != "" {
			out = append(out, x)
		}
	}
	return out
}

// waitingLines shows up to three batches waiting for review.
func (m *Model) waitingLines(w int) []string {
	var out []string
	for _, b := range m.batches {
		if b.Column != "review" && b.Column != "feedback" {
			continue
		}
		if len(out) == waitingShown {
			break
		}
		open := b.Counts.Hunks - b.Counts.Accepted - b.Counts.Rejected
		line := "  " + m.st.chipTag.Render(trunc(b.Topic, 12)) + " " + m.st.strong.Render(trunc(b.Title, max(10, w-50))) +
			m.st.dim.Render(" · "+m.t("openN", open))
		if b.Questions > 0 {
			line += " " + m.st.chipWarn.Render(m.n("questions", b.Questions))
		}
		out = append(out, line)
	}
	return out
}

func (m *Model) ago(t time.Time) string {
	if t.IsZero() {
		return ""
	}
	mins := int(time.Since(t).Minutes())
	switch {
	case mins < 60:
		return m.t("agoMin", max(1, mins))
	case mins < minutesPerDay:
		return m.t("agoHour", mins/60)
	}
	return m.t("agoDay", mins/minutesPerDay)
}
