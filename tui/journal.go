package tui

import (
	"fmt"
	"strings"

	tea "github.com/charmbracelet/bubbletea"

	"git.arianw.de/shrippen/hansei/core/service"
)

// The journal: every write to the vault, with its diff and undo.

func (m *Model) onJournalKey(key string) tea.Cmd {
	switch key {
	case "j", "down":
		m.ji = clamp(m.ji+1, 0, len(m.journal)-1)
	case "k", "up":
		m.ji = clamp(m.ji-1, 0, len(m.journal)-1)
	case "u":
		if m.ji >= len(m.journal) {
			return nil
		}
		e := m.journal[m.ji]
		if e.Covered {
			m.setToast(m.t("undoLater"))
			return nil
		}
		return func() tea.Msg {
			if _, err := m.api.UndoFile(e.Batch, e.Path); err != nil {
				return errMsg{err}
			}
			return m.loadJournal()()
		}
	case "U":
		if m.ji < len(m.journal) {
			return m.undoBatch(m.journal[m.ji].Batch)
		}
	case "enter", "d":
		// What this write changed, before you undo it.
		if m.ji < len(m.journal) {
			return m.journalDiff(m.journal[m.ji])
		}
	case "b":
		if m.ji < len(m.journal) {
			e := m.journal[m.ji]
			return func() tea.Msg { return openMsg{id: e.Batch, path: e.Path} }
		}
	}
	return nil
}

func (m *Model) journalDiff(e service.JournalView) tea.Cmd {
	return func() tea.Msg {
		c, err := m.api.JournalDiff(e.ID)
		if err != nil {
			return errMsg{err}
		}
		return journalDiffMsg{title: e.Path + " · " + e.Time.Format("02.01. 15:04"), cmp: c}
	}
}

func (m *Model) undoBatch(id string) tea.Cmd {
	return func() tea.Msg {
		if _, err := m.api.UndoBatch(id); err != nil {
			return errMsg{err}
		}
		return m.loadJournal()()
	}
}

func (m *Model) viewJournal() string {
	if len(m.journal) == 0 {
		return m.st.dim.Render(m.t("journalEmpty"))
	}
	lines := []string{m.st.label.Render(strings.ToUpper(m.t("tab.journal")))}
	h := m.bodyHeight() - 1
	start := max(0, m.ji-h+2)
	lastBatch := ""
	for i := start; i < len(m.journal) && len(lines) < h+1; i++ {
		e := m.journal[i]
		// A header per batch.
		if e.Batch != lastBatch {
			lastBatch = e.Batch
			lines = append(lines, m.st.label.Render(trunc(e.Title, m.w-4)))
		}
		mark := ""
		if e.Undone {
			mark = m.st.chipDim.Render(" " + m.t("undoneMark"))
		}
		if e.New {
			mark += m.st.chipInfo.Render(" " + m.t("newMark"))
		}
		row := fmt.Sprintf("%s  %-48s %s%s", e.Time.Format("02.01. 15:04"), trunc(e.Path, 48),
			m.st.add.Render(fmt.Sprintf("+%d", e.Added))+" "+m.st.del.Render(fmt.Sprintf("-%d", e.Removed)), mark)
		if i == m.ji {
			row = m.st.key.Render("▌ ") + row
		} else {
			row = "  " + row
		}
		lines = append(lines, row)
	}
	return strings.Join(lines, "\n")
}
