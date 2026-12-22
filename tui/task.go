package tui

import (
	"path"
	"strings"
	"time"

	tea "github.com/charmbracelet/bubbletea"

	"git.arianw.de/shrippen/hansei/core/service"
)

// The screen for a new task: text, folders, provider, estimate.

var taskTemplates = []string{"template1", "template2", "template3"}

// refusedTask is the error of a task or feedback that did not start, with its text.
type refusedTask struct {
	error
	text string
}

// Task screen.
func (m *Model) openTask() tea.Cmd {
	m.back, m.screen = m.screen, scrTask
	m.taskField, m.estimate, m.findOnly = 0, nil, false
	m.scopeSel, m.scopeRow = map[string]bool{}, 0
	m.task.SetValue(m.draft)
	m.draft = ""
	m.task.Focus()
	for i, p := range m.status.Providers {
		if p.Default {
			m.taskProv = i
		}
	}
	return nil
}

func (m *Model) taskInput() service.TaskInput {
	var scope []string
	for _, f := range m.status.Scopes {
		if m.scopeSel[f] {
			scope = append(scope, f)
		}
	}
	in := service.TaskInput{Instruction: m.task.Value(), Scope: scope, FindOnly: m.findOnly}
	if m.taskProv < len(m.status.Providers) {
		in.Provider = m.status.Providers[m.taskProv].Name
	}
	return in
}

func (m *Model) onTaskKey(k tea.KeyMsg) tea.Cmd {
	switch k.String() {
	case "esc":
		m.screen = m.back
		m.task.Blur()
		return nil
	case "tab":
		m.taskField = (m.taskField + 1) % 2
		if m.taskField == 0 {
			m.task.Focus()
		} else {
			m.task.Blur()
		}
		return m.estimateCmd()
	case "ctrl+f":
		m.findOnly = !m.findOnly
		return nil
	case "ctrl+t":
		m.nextTemplate()
		return m.estimateCmd()
	case "ctrl+p":
		if n := len(m.status.Providers); n > 0 {
			m.taskProv = (m.taskProv + 1) % n
		}
		return m.estimateCmd()
	case "ctrl+s":
		in := m.taskInput()
		if strings.TrimSpace(in.Instruction) == "" {
			return nil
		}
		m.screen = scrBoard
		m.task.Blur()
		return func() tea.Msg {
			if _, err := m.api.Task(in); err != nil {
				return errMsg{refusedTask{err, in.Instruction}}
			}
			return m.loadBatches()()
		}
	}
	// The folder list: j/k to move, space to pick; a folder covers its sub folders.
	if m.taskField == 1 {
		switch k.String() {
		case "j", "down":
			m.scopeRow = clamp(m.scopeRow+1, 0, len(m.status.Scopes)-1)
		case "k", "up":
			m.scopeRow = clamp(m.scopeRow-1, 0, len(m.status.Scopes)-1)
		case " ":
			if m.scopeRow < len(m.status.Scopes) {
				f := m.status.Scopes[m.scopeRow]
				if !m.scopeCovered(f) || m.scopeSel[f] {
					m.scopeSel[f] = !m.scopeSel[f]
					for g := range m.scopeSel {
						if strings.HasPrefix(g, f+"/") {
							delete(m.scopeSel, g)
						}
					}
				}
				return m.estimateCmd()
			}
		}
		return nil
	}
	var cmd tea.Cmd
	m.task, cmd = m.task.Update(k)
	return tea.Batch(cmd, m.estimateDebounced())
}

func (m *Model) nextTemplate() {
	cur := m.task.Value()
	next := 0
	for i, k := range taskTemplates {
		if cur == m.t(k) {
			next = (i + 1) % len(taskTemplates)
		}
	}
	if cur != "" && next == 0 && cur != m.t(taskTemplates[len(taskTemplates)-1]) {
		return // your own text stays
	}
	m.task.SetValue(m.t(taskTemplates[next]))
}

func (m *Model) estimateCmd() tea.Cmd {
	in := m.taskInput()
	return func() tea.Msg {
		e, err := m.api.Estimate(in)
		if err != nil {
			return errMsg{err}
		}
		return estimateMsg(e)
	}
}

func (m *Model) estimateDebounced() tea.Cmd {
	return tea.Tick(400*time.Millisecond, func(time.Time) tea.Msg { return m.estimateCmd()() })
}

// scopeCovered: the folder or one of its parents is picked.
func (m *Model) scopeCovered(f string) bool {
	for g, on := range m.scopeSel {
		if on && (f == g || strings.HasPrefix(f, g+"/")) {
			return true
		}
	}
	return false
}

func (m *Model) viewTask() string {
	lines := []string{m.st.title.Render(m.t("newTask")), ""}
	lines = append(lines, m.task.View(), "")
	lines = append(lines, m.st.label.Render(strings.ToUpper(m.t("scope")))+m.st.dim.Render("  "+m.t("scopeAll")))
	// The folders as a list with boxes; sub folders indented.
	for i, f := range m.status.Scopes {
		box := "[ ]"
		switch {
		case m.scopeSel[f]:
			box = m.st.key.Render("[x]")
		case m.scopeCovered(f):
			box = m.st.dim.Render("[x]")
		}
		depth := strings.Count(f, "/")
		name := strings.Repeat("  ", depth) + path.Base(f)
		row := box + " " + name
		if m.taskField == 1 && i == m.scopeRow {
			row = m.st.key.Render("▌") + row
		} else {
			row = " " + row
		}
		lines = append(lines, row)
	}

	prov := ""
	if m.taskProv < len(m.status.Providers) {
		p := m.status.Providers[m.taskProv]
		prov = p.Name + " · " + p.Model
	}
	lines = append(lines, "", m.st.label.Render(strings.ToUpper(m.t("provider"))+"  ")+m.st.strong.Render(prov)+m.st.dim.Render("  (Ctrl+P)"))
	find := "○ "
	if m.findOnly {
		find = "● "
	}
	lines = append(lines, m.st.label.Render(strings.ToUpper(m.t("findOnly"))+"  ")+m.st.strong.Render(find)+m.st.dim.Render("  (Ctrl+F) · "+m.t("templates")+" (Ctrl+T)"))
	if e := m.estimate; e != nil {
		est := m.t("estimate", (e.Tokens+500)/1000)
		if e.HasPrice {
			est += " · " + m.t("estimateCost", e.Cost, e.Currency)
		}
		if len(e.Blocked) > 0 {
			est += " · " + m.st.chipWarn.Render(m.t("localBlocked", len(e.Blocked)))
		}
		lines = append(lines, "", m.st.muted.Render(est))
	}
	action := m.t("createBatch")
	if m.findOnly {
		action = m.t("findNotes")
	}
	lines = append(lines, "", m.st.key.Render("Ctrl+S ")+m.st.strong.Render(action))
	return strings.Join(lines, "\n")
}
