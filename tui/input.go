package tui

import (
	"strings"

	"github.com/charmbracelet/bubbles/textinput"
	tea "github.com/charmbracelet/bubbletea"
	"github.com/charmbracelet/lipgloss"

	"git.arianw.de/shrippen/hansei/core/service"
)

// The input line at the bottom: feedback, reasons, keys and settings values.

// openInput shows the bottom input line.
func (m *Model) openInput(kind inputKind) {
	m.inKind, m.quick, m.remember, m.regen = kind, "", false, false
	m.input.EchoMode = textinput.EchoNormal
	m.input.SetValue("")
	m.input.Focus()
}

func (m *Model) closeInput() {
	m.inKind = inputNone
	m.input.Blur()
}

func (m *Model) onInputKey(k tea.KeyMsg) tea.Cmd {
	key := k.String()
	switch key {
	case "esc":
		m.closeInput()
		return nil
	case "tab":
		switch m.inKind {
		case inputFeedback:
			m.fbScope = (m.fbScope + 1) % len(fbScopes)
		case inputReason:
			m.regen = !m.regen
		}
		return nil
	case "ctrl+r":
		m.remember = !m.remember
		return nil
	case "enter":
		return m.submitInput()
	}
	if m.input.Value() == "" && m.pickReason(key) {
		return nil
	}
	var cmd tea.Cmd
	m.input, cmd = m.input.Update(k)
	return cmd
}

func (m *Model) submitInput() tea.Cmd {
	text := strings.TrimSpace(m.input.Value())
	kind := m.inKind
	m.closeInput()
	id, p := m.batchID, m.path
	quick, remember, regen := m.quick, m.remember, m.regen

	switch kind {
	case inputReason:
		reason := text
		if reason == "" && quick != "" {
			reason = m.reasonLabel(quick)
		}
		h := m.currentHunk()
		if h == nil {
			return nil
		}
		hid := h.ID
		return func() tea.Msg {
			r, err := m.api.Decide(id, p, hid, "rejected", reason)
			if err != nil {
				return errMsg{err}
			}
			if regen {
				if _, err := m.api.Feedback(service.FeedbackInput{Batch: id, Scope: "hunk", Path: p, Hunk: hid, Text: firstNonEmpty(reason, m.t("regen")), Quick: quick}); err != nil {
					return errMsg{err}
				}
			}
			return decideMsg(r)
		}
	case inputFeedback:
		if text == "" && quick == "" {
			return nil
		}
		in := service.FeedbackInput{Batch: id, Scope: fbScopes[m.fbScope], Text: text, Quick: quick, Remember: remember}
		if in.Scope != "batch" {
			in.Path = p
		}
		if h := m.currentHunk(); h != nil && in.Scope == "hunk" {
			in.Hunk = h.ID
		}
		return func() tea.Msg {
			if _, err := m.api.Feedback(in); err != nil {
				return errMsg{refusedTask{err, in.Text}}
			}
			return nil
		}
	case inputSetting:
		return m.submitSetting(text)
	case inputKey:
		prov := m.keyFor
		return func() tea.Msg {
			if err := m.api.SetKey(prov, text); err != nil {
				return errMsg{err}
			}
			return toastMsg(prov + " ✓")
		}
	}
	return nil
}

func (m *Model) viewInput() string {
	var label string
	switch m.inKind {
	case inputFeedback:
		target := m.t("scope." + fbScopes[m.fbScope])
		label = m.st.chipInfo.Render(m.t("prompt.fb", target))
		if m.remember {
			label += m.st.chipWarn.Render(" · " + m.t("remember"))
		}
	case inputReason:
		label = m.st.chipFail.Render(m.t("prompt.reason"))
		if m.regen {
			label += m.st.chipInfo.Render(" · " + m.t("regen"))
		}
	case inputKey:
		label = m.st.chipWarn.Render(m.t("prompt.key", m.keyFor))
	case inputSetting:
		label = m.st.chipInfo.Render(m.settingPrompt())
	}
	if m.quick != "" {
		label += m.st.key.Render(" [" + m.reasonLabel(m.quick) + "]")
	}
	m.input.Width = max(10, m.w-lipgloss.Width(label)-4)
	return label + " " + m.input.View()
}
