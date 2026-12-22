package tui

import (
	"fmt"
	"strings"

	tea "github.com/charmbracelet/bubbletea"
	"github.com/charmbracelet/lipgloss"

	"git.arianw.de/shrippen/hansei/core/service"
)

// The board: batches and checks as cards in columns.

const (
	boardColumns = 5
	cardHeight   = 4
	emptyColumn  = 6 // width of a board column without cards
)

// Board keys.
func (m *Model) onBoardKey(key string) tea.Cmd {
	cols := m.boardColumns()
	switch key {
	case "h", "left":
		m.col = clamp(m.col-1, 0, len(cols)-1)
		m.row = 0
	case "l", "right":
		m.col = clamp(m.col+1, 0, len(cols)-1)
		m.row = 0
	case "j", "down":
		m.row = clamp(m.row+1, 0, len(cols[m.col].cards)-1)
	case "k", "up":
		m.row = clamp(m.row-1, 0, len(cols[m.col].cards)-1)
	case "enter", "b":
		c := m.selectedCard(cols)
		if c == nil {
			return nil
		}
		if c.rule != "" {
			return m.fromFinding(c.rule)
		}
		if key == "enter" {
			return func() tea.Msg { return openMsg{id: c.id} }
		}
	case "d":
		if c := m.selectedCard(cols); c != nil && c.id != "" {
			id := c.id
			return func() tea.Msg {
				if err := m.api.Discard(id); err != nil {
					return errMsg{err}
				}
				return nil
			}
		}
	case "c":
		if c := m.selectedCard(cols); c != nil && c.id != "" {
			return m.cancel(c.id)
		}
	}
	return nil
}

type card struct {
	id, rule    string
	title, meta string
	info        string
	topic, note string
	noteStyle   lipgloss.Style
	bar         string
}

type column struct {
	key   string
	style lipgloss.Style
	cards []card
}

func (m *Model) boardColumns() []column {
	cols := []column{
		{key: "col.findings", style: m.st.chipTag},
		{key: "col.working", style: m.st.chipWarn},
		{key: "col.review", style: m.st.chipTag},
		{key: "col.feedback", style: m.st.chipInfo},
		{key: "col.done", style: m.st.chipOK},
	}
	for _, f := range m.home.Findings {
		cols[0].cards = append(cols[0].cards, card{rule: string(f.Rule), title: m.home.Titles[string(f.Rule)],
			meta: m.countText(f.Count, len(f.Paths))})
	}
	for _, b := range m.batches {
		c := card{id: b.ID, title: b.Title, topic: b.Topic,
			meta: m.n("doneFiles", b.Counts.Files) + " · " + m.n("hunks", b.Counts.Hunks), bar: m.progressBar(b.Counts, 18)}
		// Age, provider and cost, like the app's cards.
		c.info = strings.Join(nonEmpty(m.ago(b.Created), b.Provider, costText(b.Usage)), " · ")
		i := -1
		switch b.Column {
		case "working":
			i = 1
			c.note, c.noteStyle = trunc(m.progress[b.ID], 30), m.st.chipWarn
		case "review":
			i = 2
		case "feedback":
			i = 3
			if b.Questions > 0 {
				c.note, c.noteStyle = m.n("questions", b.Questions), m.st.chipInfo
			} else {
				c.note, c.noteStyle = m.t("revising", maxVersions(b)+1), m.st.chipInfo
			}
		case "done":
			i = 4
			c.meta = b.Updated.Format("02.01. 15:04") + " · " + m.n("doneFiles", b.Counts.Files)
			c.info = strings.Join(nonEmpty(b.Provider, costText(b.Usage)), " · ")
		case "failed":
			i = 1
			c.note, c.noteStyle = trunc(b.Error, 40), m.st.chipFail
		}
		if i >= 0 {
			cols[i].cards = append(cols[i].cards, c)
		}
	}
	return cols
}

func maxVersions(b service.BatchSummary) int {
	n := 1
	for _, f := range b.Files {
		n = max(n, f.Versions)
	}
	return n
}

func (m *Model) selectedCard(cols []column) *card {
	if m.col >= len(cols) || m.row >= len(cols[m.col].cards) || m.row < 0 {
		return nil
	}
	return &cols[m.col].cards[m.row]
}

func (m *Model) viewBoard() string {
	cols := m.boardColumns()
	m.col = clamp(m.col, 0, len(cols)-1)
	m.row = clamp(m.row, 0, len(cols[m.col].cards)-1)
	// Empty columns shrink to a narrow strip; the others share the rest.
	empty := 0
	for i, c := range cols {
		if len(c.cards) == 0 && i != m.col {
			empty++
		}
	}
	full := max(1, len(cols)-empty)
	cwFull := max(18, (m.w-empty*emptyColumn-full+1)/full)
	h := m.bodyHeight()

	var rendered []string
	for i, c := range cols {
		cw := cwFull
		if len(c.cards) == 0 && i != m.col {
			cw = emptyColumn
			strip := []string{c.style.Render("0"), c.style.Render(strings.Repeat("━", cw-1))}
			for _, r := range []rune(strings.ToUpper(m.t(c.key))) {
				strip = append(strip, m.st.dim.Render(string(r)))
			}
			rendered = append(rendered, fit(strings.Join(strip, "\n"), cw, h))
			continue
		}
		var lines []string
		head := m.st.label.Render(strings.ToUpper(m.t(c.key))) + c.style.Render(fmt.Sprintf("  %d", len(c.cards)))
		lines = append(lines, head, c.style.Render(strings.Repeat("━", cw-1)))
		for j, cd := range c.cards {
			lines = append(lines, m.renderCard(cd, cw-1, i == m.col && j == m.row)...)
		}
		rendered = append(rendered, fit(strings.Join(lines, "\n"), cw, h))
	}
	return lipgloss.JoinHorizontal(lipgloss.Top, rendered...)
}

func (m *Model) renderCard(c card, w int, selected bool) []string {
	border := m.st.p.border
	if selected {
		border = m.st.p.accent
	}
	var body []string
	if c.topic != "" {
		body = append(body, m.st.chipTag.Render(trunc(c.topic, w-4)))
	}
	body = append(body, m.st.strong.Render(trunc(c.title, w-4)))
	if c.note != "" {
		body = append(body, c.noteStyle.Render(trunc(c.note, w-4)))
	}
	body = append(body, m.st.dim.Render(trunc(c.meta, w-4)))
	if c.info != "" {
		body = append(body, m.st.dim.Render(trunc(c.info, w-4)))
	}
	if c.bar != "" {
		body = append(body, c.bar)
	}
	box := lipgloss.NewStyle().Border(lipgloss.NormalBorder()).BorderForeground(border).Width(w-2).Padding(0, 1)
	return strings.Split(box.Render(strings.Join(body, "\n")), "\n")
}
