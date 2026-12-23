package tui

import (
	tea "github.com/charmbracelet/bubbletea"

	"git.arianw.de/shrippen/hansei/core/service"
)

// The review screen: which batch, file and change is shown, and its keys.

// reviewable are the batches the review screen walks through.
func (m *Model) reviewable() []service.BatchSummary {
	var out []service.BatchSummary
	for _, b := range m.batches {
		if b.Column == "review" || b.Column == "feedback" || b.ID == m.batchID {
			out = append(out, b)
		}
	}
	return out
}

// pickBatch keeps the current batch or selects the first waiting one.
func (m *Model) pickBatch() tea.Cmd {
	list := m.reviewable()
	for _, b := range list {
		if b.ID == m.batchID {
			return nil
		}
	}
	if len(list) == 0 {
		m.batchID, m.batch, m.path, m.file = "", nil, "", nil
		return nil
	}
	m.batchID, m.path, m.file = list[0].ID, "", nil
	return m.loadBatch(m.batchID)
}

// pickFile keeps the current file or takes the one the batch opens with.
func (m *Model) pickFile() tea.Cmd {
	if m.batch == nil || len(m.batch.Files) == 0 {
		m.path, m.file = "", nil
		return nil
	}
	for _, f := range m.batch.Files {
		if f.Path == m.path {
			return m.loadFile()
		}
	}
	m.path = m.batch.First
	return m.loadFile()
}

func (m *Model) afterDecide(r service.DecideResult) tea.Cmd {
	if r.Message != "" {
		m.setToast(r.Message)
	}
	if r.Done {
		m.done = &r
	}
	cmds := []tea.Cmd{m.loadBatch(m.batchID), m.loadBatches(), m.loadHome()}
	if r.Written || r.Skipped {
		// Move on to the next open file of the batch.
		if r.NextFile != "" {
			m.path = r.NextFile
		}
		return tea.Batch(cmds...)
	}
	m.hunk = r.Next
	return tea.Batch(append(cmds, m.loadFile())...)
}

func (m *Model) onDoneKey(key string) tea.Cmd {
	switch key {
	case "enter":
		m.done = nil
		for _, b := range m.reviewable() {
			if b.ID != m.batchID && b.Column == "review" {
				m.batchID, m.path, m.file = b.ID, "", nil
				return m.loadBatch(b.ID)
			}
		}
		m.screen = scrStart
		return m.loadHome()
	case "u":
		id := m.batchID
		m.done = nil
		return func() tea.Msg {
			if _, err := m.api.UndoBatch(id); err != nil {
				return errMsg{err}
			}
			return nil
		}
	case "esc", "q":
		m.done = nil
	}
	return nil
}

// Keys on the review screen.
func (m *Model) onReviewKey(key string) tea.Cmd {
	if m.batch == nil {
		if key == "enter" {
			return m.openTask()
		}
		return nil
	}
	f := m.file
	switch key {
	case "j", "down":
		if f != nil && m.hunk < len(f.Hunks)-1 {
			m.hunk++
			m.scrollToHunk()
		}
	case "k", "up":
		if m.hunk > 0 {
			m.hunk--
			m.scrollToHunk()
		}
	case "J":
		return m.stepFile(1)
	case "K":
		return m.stepFile(-1)
	case "]":
		return m.stepBatch(1)
	case "[":
		return m.stepBatch(-1)
	case "pgdown", "ctrl+d", " ":
		m.scroll += max(1, m.bodyHeight()-4)
	case "pgup", "ctrl+u":
		m.scroll = max(0, m.scroll-max(1, m.bodyHeight()-4))
	case "g", "home":
		m.scroll = 0
	case "G", "end":
		m.scroll = 1 << 30
	case "a":
		return m.decide("accepted", "")
	case "p":
		return m.decide("pending", "")
	case "r":
		if m.currentHunk() != nil {
			m.openInput(inputReason)
		}
	case "A":
		return m.decideFile("accepted")
	case "X":
		return m.decideFile("rejected")
	case "f":
		m.fbScope = 0
		if m.currentHunk() == nil {
			m.fbScope = 1
		}
		m.openInput(inputFeedback)
	case "F":
		m.fbScope = 2
		m.openInput(inputFeedback)
	case "e":
		return m.editExternal()
	case "R":
		return m.regenerate()
	case "v":
		return m.cycleVersion()
	case "V":
		return m.compareVersions()
	case "m":
		if m.mode == "split" {
			m.mode = "unified"
		} else {
			m.mode = "split"
		}
		return m.loadFile()
	case "z":
		m.reveal = !m.reveal
		return m.loadFile()
	case "u":
		return m.undoFile()
	case "y", "Y":
		return m.answerSuggestion(key == "y")
	case "c":
		return m.cancel(m.batchID)
	case "i":
		return m.loadRule()
	case "O":
		id, p := m.batchID, m.path
		return func() tea.Msg {
			if _, err := m.api.Reopen(id, p); err != nil {
				return errMsg{err}
			}
			return nil
		}
	}
	return nil
}

func (m *Model) currentHunk() *service.HunkView {
	if m.file == nil || m.hunk < 0 || m.hunk >= len(m.file.Hunks) {
		return nil
	}
	return &m.file.Hunks[m.hunk]
}

func (m *Model) decide(decision, reason string) tea.Cmd {
	h := m.currentHunk()
	if h == nil {
		return nil
	}
	id, p, hid := m.batchID, m.path, h.ID
	return func() tea.Msg {
		r, err := m.api.Decide(id, p, hid, decision, reason)
		if err != nil {
			return errMsg{err}
		}
		return decideMsg(r)
	}
}

func (m *Model) decideFile(decision string) tea.Cmd {
	if m.file == nil {
		return nil
	}
	id, p := m.batchID, m.path
	return func() tea.Msg {
		r, err := m.api.DecideFile(id, p, decision)
		if err != nil {
			return errMsg{err}
		}
		return decideMsg(r)
	}
}

func (m *Model) stepFile(d int) tea.Cmd {
	if m.batch == nil || len(m.batch.Files) == 0 {
		return nil
	}
	i := 0
	for j, f := range m.batch.Files {
		if f.Path == m.path {
			i = j
		}
	}
	i += d
	if i < 0 || i >= len(m.batch.Files) {
		return m.stepBatch(d)
	}
	m.path, m.file = m.batch.Files[i].Path, nil
	return m.loadFile()
}

func (m *Model) stepBatch(d int) tea.Cmd {
	list := m.reviewable()
	if len(list) == 0 {
		return nil
	}
	i := 0
	for j, b := range list {
		if b.ID == m.batchID {
			i = j
		}
	}
	i = (i + d + len(list)) % len(list)
	m.batchID, m.path, m.file, m.batch = list[i].ID, "", nil, nil
	return m.loadBatch(m.batchID)
}

func (m *Model) regenerate() tea.Cmd {
	hunk := ""
	if h := m.currentHunk(); h != nil {
		hunk = h.ID
	}
	id, p := m.batchID, m.path
	return func() tea.Msg {
		if _, err := m.api.Regenerate(id, p, hunk); err != nil {
			return errMsg{err}
		}
		return nil
	}
}

func (m *Model) cycleVersion() tea.Cmd {
	if m.file == nil || len(m.file.Versions) < 2 {
		return nil
	}
	n := m.file.Current - 1
	if n < 1 {
		n = len(m.file.Versions)
	}
	id, p := m.batchID, m.path
	return func() tea.Msg {
		if _, err := m.api.SetVersion(id, p, n); err != nil {
			return errMsg{err}
		}
		return nil
	}
}

func (m *Model) compareVersions() tea.Cmd {
	if m.file == nil || m.file.Current < 2 {
		return nil
	}
	id, p, to := m.batchID, m.path, m.file.Current
	return func() tea.Msg {
		c, err := m.api.Compare(id, p, to-1, to, "split", 3)
		if err != nil {
			return errMsg{err}
		}
		return compareMsg(c)
	}
}

func (m *Model) undoFile() tea.Cmd {
	if m.file == nil || m.file.Status != "applied" {
		return nil
	}
	id, p := m.batchID, m.path
	return func() tea.Msg {
		if _, err := m.api.UndoFile(id, p); err != nil {
			return errMsg{err}
		}
		return nil
	}
}

func (m *Model) answerSuggestion(accept bool) tea.Cmd {
	if m.batch == nil {
		return nil
	}
	for _, s := range m.batch.Suggestions {
		if s.Status != "open" {
			continue
		}
		id, sid := m.batchID, s.ID
		return func() tea.Msg {
			if _, err := m.api.Suggestion(id, sid, accept); err != nil {
				return errMsg{err}
			}
			return nil
		}
	}
	return nil
}

func (m *Model) loadRule() tea.Cmd {
	h := m.currentHunk()
	if h == nil || h.Rule == "" {
		return nil
	}
	ref := h.Rule
	return func() tea.Msg {
		r, err := m.api.RuleSection(ref)
		if err != nil {
			return errMsg{err}
		}
		return ruleMsg(r)
	}
}

// scrollToHunk moves the viewport so the current hunk header sits near the top.
func (m *Model) scrollToHunk() {
	if m.file == nil || len(m.file.Hunks) == 0 {
		return
	}
	_, at := m.renderDiff(m.file, m.file.Rows, max(40, m.w-leftWidth-rightWidth-2), true)
	if m.hunk < len(at) {
		m.scroll = max(0, at[m.hunk]-3)
	}
}
