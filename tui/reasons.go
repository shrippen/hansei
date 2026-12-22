package tui

import (
	"fmt"
	"strconv"

	"github.com/charmbracelet/lipgloss"

	"git.arianw.de/shrippen/hansei/core/service"
)

const reasonSep = " · "

// reasons lists the quick reasons the open input offers; the digit 1 picks the first. With no
// input open these are the ones for feedback.
func (m *Model) reasons() []service.ReasonView {
	var out []service.ReasonView
	for _, r := range m.status.Reasons {
		offered := r.Feedback
		if m.inKind == inputReason {
			offered = r.Reject
		}
		if offered {
			out = append(out, r)
		}
	}
	return out
}

// pickReason selects the reason of a digit, or clears it when chosen again.
func (m *Model) pickReason(key string) bool {
	if m.inKind != inputReason && m.inKind != inputFeedback {
		return false
	}
	n, err := strconv.Atoi(key)
	list := m.reasons()
	if err != nil || n < 1 || n > len(list) {
		return false
	}
	if code := list[n-1].Code; m.quick != code {
		m.quick = code
	} else {
		m.quick = ""
	}
	return true
}

// reasonLabel is the name of a reason, "" for a code the core does not know (any more).
func (m *Model) reasonLabel(code string) string {
	for _, r := range m.status.Reasons {
		if r.Code == code {
			return r.Label
		}
	}
	return ""
}

// reasonHint names the digits, e.g. "1 Fakt falsch · 2 Zu ausführlich". Lines break only
// between reasons, so a digit stays with its name.
func (m *Model) reasonHint(w int) []string {
	var lines []string
	line := ""
	for i, r := range m.reasons() {
		part := fmt.Sprintf("%d %s", i+1, r.Label)
		if line != "" && lipgloss.Width(line+reasonSep+part) > w {
			lines, line = append(lines, line), ""
		}
		if line != "" {
			line += reasonSep
		}
		line += part
	}
	return append(lines, line)
}
