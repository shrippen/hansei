package tui

import (
	"encoding/json"
	"errors"
	"strings"

	tea "github.com/charmbracelet/bubbletea"

	"git.arianw.de/shrippen/hansei/core/batch"
	"git.arianw.de/shrippen/hansei/core/service"
)

// Update routes messages and keys.
func (m *Model) Update(msg tea.Msg) (tea.Model, tea.Cmd) {
	switch msg := msg.(type) {
	case tea.WindowSizeMsg:
		m.w, m.h = msg.Width, msg.Height
		m.task.SetWidth(max(20, m.w-8))
		return m, nil
	case tickMsg:
		return m, tickCmd()
	case statusMsg:
		m.status = service.StatusView(msg)
		if m.status.Style != "" && m.status.Style != m.style {
			m.style, m.st = m.status.Style, newStyles(m.status.Style)
		}
		return m, nil
	case homeMsg:
		m.home = service.HomeView(msg)
		return m, nil
	case batchesMsg:
		m.batches = msg
		return m, m.pickBatch()
	case batchMsg:
		b := service.BatchView(msg)
		m.batch = &b
		return m, m.pickFile()
	case fileMsg:
		f := service.FileView(msg)
		keep := m.file != nil && m.file.Path == f.Path && m.file.Batch == f.Batch
		m.file = &f
		if !keep {
			m.hunk, m.scroll = f.First, 0
		}
		m.hunk = clamp(m.hunk, 0, len(f.Hunks)-1)
		m.scrollToHunk()
		return m, nil
	case journalMsg:
		m.journal = msg
		m.ji = clamp(m.ji, 0, len(m.journal)-1)
		return m, nil
	case settingsMsg:
		m.settings = service.SettingsView(msg)
		return m, nil
	case estimateMsg:
		e := service.Estimate(msg)
		m.estimate = &e
		return m, nil
	case compareMsg:
		c := service.CompareView(msg)
		m.compare, m.compareFile, m.compareTitle = &c, nil, ""
		return m, nil
	case journalDiffMsg:
		c := msg.cmp
		m.compare, m.compareTitle = &c, msg.title
		m.compareFile = &service.FileView{Mode: defaultMode}
		return m, nil
	case findingsMsg:
		f := service.FindingsView(msg)
		m.findings = &f
		return m, nil
	case ruleMsg:
		r := service.RuleSectionView(msg)
		m.rule = &r
		return m, nil
	case decideMsg:
		return m, m.afterDecide(service.DecideResult(msg))
	case openMsg:
		m.screen, m.batchID, m.path, m.file = scrReview, msg.id, msg.path, nil
		return m, tea.Batch(m.loadBatches(), m.loadBatch(msg.id))
	case toastMsg:
		m.setToast(string(msg))
		return m, nil
	case errMsg:
		m.onError(msg.err)
		return m, nil
	case eventMsg:
		return m, tea.Batch(m.onEvent(service.Event(msg)), m.waitEvent())
	case tea.MouseMsg:
		return m, m.onMouse(msg)
	case tea.KeyMsg:
		return m, m.onKey(msg)
	}
	return m, nil
}

// onError shows an error; the text of a refused task or feedback waits for the next task.
func (m *Model) onError(err error) {
	var refused refusedTask
	if errors.As(err, &refused) {
		m.draft = strings.TrimSpace(m.draft + "\n\n" + refused.text) // an earlier one may still wait
	}
	m.err = err.Error()
	m.setToast("")
}

// onEvent refreshes what an event touches.
func (m *Model) onEvent(e service.Event) tea.Cmd {
	switch e.Kind {
	case service.EventProgress:
		m.progress[e.Batch] = e.Text
		return nil
	case service.EventAI:
		s := m.aiText[e.Batch] + e.Text
		if r := []rune(s); len(r) > aiTextKeep {
			s = string(r[len(r)-aiTextKeep:])
		}
		m.aiText[e.Batch] = s
		return nil
	case service.EventToast:
		m.setToast(e.Text)
		return nil
	case service.EventError:
		m.err = e.Text
		return nil
	case service.EventUsage:
		m.liveUsage(e)
		return nil
	case service.EventSettings:
		return tea.Batch(m.loadStatus(), m.loadSettings(), m.loadHome())
	case service.EventVault:
		if m.findings != nil {
			return tea.Batch(m.loadHome(), m.loadFindings())
		}
		return m.loadHome()
	case service.EventBatch:
		delete(m.progress, e.Batch)
		delete(m.live, e.Batch)
		cmds := []tea.Cmd{m.loadBatches(), m.loadHome()}
		if e.Batch == m.batchID {
			delete(m.aiText, e.Batch)
			cmds = append(cmds, m.loadBatch(e.Batch))
		}
		if m.screen == scrJournal {
			cmds = append(cmds, m.loadJournal())
		}
		return tea.Batch(cmds...)
	}
	return nil
}

// liveUsage decodes a usage event.
func (m *Model) liveUsage(e service.Event) {
	var u batch.Usage
	if json.Unmarshal([]byte(e.Text), &u) == nil {
		m.live[e.Batch] = u
	}
}

// onKey handles keys: global ones first, then the active input, then the screen.
func (m *Model) onKey(k tea.KeyMsg) tea.Cmd {
	key := k.String()
	if key == "ctrl+c" {
		return tea.Quit
	}
	m.err = ""

	if m.inKind != inputNone {
		return m.onInputKey(k)
	}
	if m.screen == scrTask {
		return m.onTaskKey(k)
	}
	if m.help {
		m.help = false
		return nil
	}
	if m.compare != nil {
		if key == "esc" || key == "q" || key == "V" || key == "enter" {
			m.compare = nil
		}
		return nil
	}
	if m.rule != nil {
		if key == "esc" || key == "q" || key == "i" {
			m.rule = nil
		}
		return nil
	}
	if m.done != nil {
		return m.onDoneKey(key)
	}

	switch key {
	case "q":
		return tea.Quit
	case "?":
		m.help = true
		return nil
	case "s":
		m.screen = scrStart
		return m.loadHome()
	case "w":
		if m.screen == scrBoard {
			m.screen = scrReview
			return m.pickBatch()
		}
		m.screen = scrBoard
		return tea.Batch(m.loadBatches(), m.loadHome())
	case "tab":
		if m.screen != scrReview {
			m.screen = scrReview
			return m.pickBatch()
		}
	case "o":
		m.screen = scrJournal
		return m.loadJournal()
	case ",":
		m.screen = scrSettings
		return m.loadSettings()
	case "n":
		return m.openTask()
	case "esc":
		if m.screen == scrJournal || m.screen == scrSettings {
			m.screen = scrStart
			return m.loadHome()
		}
	}

	switch m.screen {
	case scrReview:
		return m.onReviewKey(key)
	case scrBoard:
		return m.onBoardKey(key)
	case scrJournal:
		return m.onJournalKey(key)
	case scrSettings:
		return m.onSettingsKey(key)
	case scrStart:
		return m.onStartKey(key)
	}
	return nil
}

func firstNonEmpty(a, b string) string {
	if a != "" {
		return a
	}
	return b
}

func contains(list []string, s string) bool {
	for _, x := range list {
		if x == s {
			return true
		}
	}
	return false
}

func ptr[T any](v T) *T { return &v }

func clamp(v, lo, hi int) int {
	if hi < lo {
		return lo
	}
	return min(max(v, lo), hi)
}
