package tui

import (
	tea "github.com/charmbracelet/bubbletea"
)

// hit is a clickable area of the last frame.
type hit struct {
	y, x0, x1 int
	batch     string
	path      string
	hunk      int
}

func (m *Model) addHit(h hit) { m.hits = append(m.hits, h) }

// onClick selects what was clicked: a batch or file in the list, a change header in the diff.
func (m *Model) onClick(x, y int) tea.Cmd {
	for _, h := range m.hits {
		if y != h.y || x < h.x0 || x >= h.x1 {
			continue
		}
		switch {
		case h.hunk >= 0:
			m.hunk = h.hunk
			return nil
		case h.path != "":
			m.path, m.file = h.path, nil
			return m.loadFile()
		case h.batch != "":
			if h.batch == m.batchID {
				return nil
			}
			m.batchID, m.path, m.file, m.batch = h.batch, "", nil, nil
			return m.loadBatch(h.batch)
		}
	}
	return nil
}

func (m *Model) onMouse(msg tea.MouseMsg) tea.Cmd {
	if m.screen != scrReview {
		return nil
	}
	switch msg.Button {
	case tea.MouseButtonWheelUp:
		m.scroll = max(0, m.scroll-3)
	case tea.MouseButtonWheelDown:
		m.scroll += 3
	case tea.MouseButtonLeft:
		if msg.Action == tea.MouseActionPress {
			return m.onClick(msg.X, msg.Y)
		}
	}
	return nil
}
