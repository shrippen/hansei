package tui

import (
	"fmt"
	"path"
	"sort"
	"strings"

	"github.com/charmbracelet/lipgloss"

	"git.arianw.de/shrippen/hansei/core/batch"
	"git.arianw.de/shrippen/hansei/core/service"
)

// How the review screen looks: batches on the left, diff in the middle, thread on the right.

const (
	leftWidth   = 30
	rightWidth  = 38
	minForLeft  = 96
	minForRight = 136
	ruleLines   = 12 // lines of a rule shown above the diff
)

func (m *Model) viewReview() string {
	h := m.bodyHeight()
	lw, rw := 0, 0
	if m.w >= minForLeft {
		lw = leftWidth
	}
	if m.w >= minForRight {
		rw = rightWidth
	}
	cw := m.w - lw - rw
	if lw > 0 {
		cw--
	}
	if rw > 0 {
		cw--
	}

	center := m.viewDiffPane(cw, h, lw+min(lw, 1))
	parts := []string{}
	sep := m.st.border.Render(strings.TrimSuffix(strings.Repeat("│\n", h), "\n"))
	if lw > 0 {
		parts = append(parts, fit(m.viewBatchList(lw, h), lw, h), sep)
	}
	parts = append(parts, fit(center, cw, h))
	if rw > 0 {
		parts = append(parts, sep, fit(m.viewThread(rw, h), rw, h))
	}
	return lipgloss.JoinHorizontal(lipgloss.Top, parts...)
}

func (m *Model) viewBatchList(w, h int) string {
	var b strings.Builder
	b.WriteString(m.st.label.Render(strings.ToUpper(m.t("batches"))) + "\n")
	list := m.reviewable()
	if len(list) == 0 {
		for _, l := range wrap(m.t("noBatches"), w-1) {
			b.WriteString(m.st.dim.Render(l) + "\n")
		}
		return b.String()
	}
	y := headerLines + 1
	for _, bs := range list {
		active := bs.ID == m.batchID
		c := bs.Counts
		mark := "▸ "
		if active {
			mark = m.st.key.Render("▾ ")
		}
		topic := m.st.chipTag.Render(trunc(bs.Topic, 12))
		prog := " " + m.t("progressShort", c.Done, c.Files, c.Accepted+c.Rejected, c.Hunks)
		b.WriteString(mark + topic + m.st.dim.Render(prog) + "\n")
		m.addHit(hit{y: y, x0: 0, x1: w, batch: bs.ID, hunk: -1})
		m.addHit(hit{y: y + 1, x0: 0, x1: w, batch: bs.ID, hunk: -1})
		y += 3
		title := trunc(bs.Title, w-3)
		if active {
			b.WriteString("  " + m.st.strong.Render(title) + "\n")
		} else {
			b.WriteString("  " + m.st.muted.Render(title) + "\n")
		}
		b.WriteString("  " + m.progressBar(c, w-4) + "\n")
		if bs.Revising || bs.Running {
			b.WriteString("  " + m.st.chipWarn.Render(trunc(m.t("working", m.progress[bs.ID]), w-3)) + "\n")
			y++
		}
		if !active || m.batch == nil {
			continue
		}
		for _, f := range m.batch.Files {
			icon, st := m.fileIcon(f)
			name := trunc(path.Base(f.Path), w-5)
			line := "  " + st.Render(icon) + " " + name
			if f.Path == m.path {
				line = "  " + st.Render(icon) + " " + m.st.sel.Render(name)
			}
			b.WriteString(line + "\n")
			m.addHit(hit{y: y, x0: 0, x1: w, path: f.Path, hunk: -1})
			y++
		}
	}
	return b.String()
}

func (m *Model) fileIcon(f service.FileSummary) (string, lipgloss.Style) {
	switch {
	case f.Status == "applied":
		return "●", m.st.chipOK
	case f.Status == "skipped" || f.Status == "undone":
		return "–", m.st.chipDim
	case f.Status == "stale":
		return "!", m.st.chipWarn
	case f.Feedback:
		return "◆", m.st.chipInfo
	}
	return "○", m.st.chipDim
}

// progressBar shows accepted (aqua), rejected (red) and open hunks.
func (m *Model) progressBar(c batch.Counts, w int) string {
	if c.Hunks == 0 || w <= 0 {
		return m.st.filler.Render(strings.Repeat("░", max(0, w)))
	}
	acc := c.Accepted * w / c.Hunks
	rej := c.Rejected * w / c.Hunks
	rest := max(0, w-acc-rej)
	return m.st.chipOK.Render(strings.Repeat("█", acc)) + m.st.chipFail.Render(strings.Repeat("█", rej)) + m.st.filler.Render(strings.Repeat("░", rest))
}

// maxErrorLines keeps a long error (e.g. a server answer) from taking the place of the diff.
const maxErrorLines = 3

func (m *Model) viewDiffPane(w, h, x0 int) string {
	if m.batch == nil {
		return m.st.dim.Render(strings.Join(wrap(m.t("noBatches"), w), "\n"))
	}
	if m.file == nil {
		return m.viewBatchIntro(w)
	}
	f := m.file

	// Title line: file, folder, version, layout.
	title := m.st.title.Render(path.Base(f.Path)) + " " + m.st.dim.Render(path.Dir(f.Path)+"/")
	info := m.t("version", f.Current, len(f.Versions)) + " · " + f.Mode
	if len(f.Hunks) > 0 {
		info = m.t("hunk", m.hunk+1, len(f.Hunks)) + " · " + info
	}
	head := title + strings.Repeat(" ", max(1, w-lipgloss.Width(title)-lipgloss.Width(info))) + m.st.dim.Render(info)
	lines := []string{head}
	// A failed run or a batch that was not saved stays visible while you review.
	if m.batch.Error != "" {
		text := wrap("✗ "+m.batch.Error, w)
		if len(text) > maxErrorLines {
			text = append(text[:maxErrorLines-1], "…")
		}
		for _, l := range text {
			lines = append(lines, m.st.chipFail.Render(l))
		}
	}
	lines = append(lines, m.questionLines(w)...)
	// The rule behind a change (i) sits in a box above the diff.
	if m.rule != nil {
		lines = append(lines, m.ruleBox(w)...)
	}
	if f.Stale {
		lines = append(lines, m.st.chipWarn.Render("⚠ "+m.t("stale")))
	}
	if f.Status != "open" {
		lines = append(lines, m.st.chipOK.Render("● "+m.t("file."+f.Status)))
	}
	if f.Summary != "" {
		for _, l := range wrap(f.Summary, w) {
			lines = append(lines, m.st.muted.Render(l))
		}
	}
	lines = append(lines, m.st.border.Render(strings.Repeat("─", w)))

	diffLines, at := m.renderDiff(f, f.Rows, w, true)
	avail := max(0, h-len(lines)) // a small window may have no room below the head
	maxScroll := max(0, len(diffLines)-avail)
	m.scroll = clamp(m.scroll, 0, maxScroll)
	end := min(len(diffLines), m.scroll+avail)
	// Change headers are clickable.
	for i, a := range at {
		if a >= m.scroll && a < end {
			m.addHit(hit{y: headerLines + len(lines) + a - m.scroll, x0: x0, x1: x0 + w, hunk: i})
		}
	}
	lines = append(lines, diffLines[m.scroll:end]...)
	return strings.Join(lines, "\n")
}

func (m *Model) viewBatchIntro(w int) string {
	b := m.batch
	var lines []string
	lines = append(lines, m.st.title.Render(b.Title))
	if b.Error != "" {
		lines = append(lines, m.st.chipFail.Render(b.Error))
	}
	if b.Running || b.Status == "working" {
		lines = append(lines, m.st.chipWarn.Render(m.t("working", m.progress[b.ID])))
	}
	for _, l := range wrap(b.Summary, w) {
		lines = append(lines, m.st.muted.Render(l))
	}
	lines = append(lines, m.questionLines(w)...)
	// A find-only task lists the notes it found.
	for _, f := range b.Found {
		lines = append(lines, "  "+m.st.strong.Render(trunc(f.Path, w/2))+"  "+m.st.dim.Render(trunc(f.Reason, max(10, w/2-4))))
	}
	return strings.Join(lines, "\n")
}

// questionLines puts open AI questions above the diff.
func (m *Model) questionLines(w int) []string {
	if m.batch == nil {
		return nil
	}
	var out []string
	for _, msg := range m.batch.Thread {
		if msg.Question && !msg.Answered {
			for i, l := range wrap(msg.Text, w-4) {
				prefix := "  "
				if i == 0 {
					prefix = "? "
				}
				out = append(out, m.st.chipWarn.Render(prefix+l))
			}
		}
	}
	if len(out) > 0 {
		out = append(out, m.st.dim.Render("  "+m.t("answerHint")))
	}
	return out
}

// ruleBox: the rulebook section behind the current change, framed, above the diff.
func (m *Model) ruleBox(w int) []string {
	r := m.rule
	title := r.File
	if r.Heading != "" {
		title += " › " + strings.TrimLeft(r.Heading, "# ")
	}
	body := []string{m.st.strong.Render(title) + m.st.dim.Render("  (Esc)")}
	for _, l := range strings.Split(strings.TrimSpace(r.Text), "\n") {
		body = append(body, wrap(l, w-6)...)
	}
	if len(body) > ruleLines {
		body = append(body[:ruleLines], "…")
	}
	box := lipgloss.NewStyle().Border(lipgloss.NormalBorder()).BorderForeground(m.st.p.info).Padding(0, 1).Width(w - 2)
	return strings.Split(box.Render(strings.Join(body, "\n")), "\n")
}

func (m *Model) viewThread(w, h int) string {
	var lines []string
	scope := []string{}
	for i, s := range fbScopes {
		label := m.t("scope." + s)
		if m.inKind == inputFeedback && i == m.fbScope {
			label = m.st.bar.Render(" " + label + " ")
		}
		scope = append(scope, label)
	}
	lines = append(lines, m.st.label.Render(strings.ToUpper(m.t("feedback"))))
	lines = append(lines, m.st.dim.Render(strings.Join(scope, " ▸ ")))
	if m.batch == nil {
		return strings.Join(lines, "\n")
	}

	var body []string
	for _, msg := range m.batch.Thread {
		if msg.Role == "system" {
			body = append(body, m.systemLines(msg, w)...)
			continue
		}
		who, st := m.t("you"), m.st.chipInfo
		if msg.Role != "user" {
			who, st = m.t("ai"), m.st.key
		}
		text := msg.Text
		if label := m.reasonLabel(msg.Quick); label != "" {
			text = "[" + label + "] " + text
		}
		wrapped := wrap(text, w-4)
		for i, l := range wrapped {
			prefix := "   "
			if i == 0 {
				prefix = st.Render(fmt.Sprintf("%-3s", who))
			}
			style := m.st.base
			if msg.Question && !msg.Answered {
				style = m.st.chipWarn
			}
			body = append(body, prefix+style.Render(l))
		}
	}
	if t := m.aiText[m.batchID]; t != "" {
		body = append(body, m.st.key.Render(m.t("aiWriting")))
		for _, l := range wrap(t, w-4) {
			body = append(body, "   "+m.st.dim.Render(l))
		}
	}
	for _, s := range m.batch.Suggestions {
		if s.Status == "open" {
			for _, l := range wrap(m.t("suggestion", s.Text), w-2) {
				body = append(body, m.st.chipWarn.Render(l))
			}
		}
	}

	// Keep the latest messages visible.
	var hint []string
	for _, l := range m.reasonHint(w) {
		hint = append(hint, m.st.dim.Render(trunc(l, w)))
	}
	room := max(0, h-len(lines)-len(hint))
	if len(body) > room {
		body = body[len(body)-room:]
	}
	lines = append(lines, body...)
	for len(lines) < h-len(hint) {
		lines = append(lines, "")
	}
	return strings.Join(append(lines, hint...), "\n")
}

// systemLines renders a round summary: which files got which version.
func (m *Model) systemLines(msg batch.Message, w int) []string {
	text := msg.Text
	if len(msg.Versions) > 0 {
		var parts []string
		for _, p := range sortedKeys(msg.Versions) {
			parts = append(parts, fmt.Sprintf("%s → v%d", path.Base(p), msg.Versions[p]))
		}
		text = strings.Join(parts, " · ")
	}
	var out []string
	for _, l := range wrap("── "+text+" ──", w) {
		out = append(out, m.center(m.st.dim.Render(l), w))
	}
	return out
}

func sortedKeys(mp map[string]int) []string {
	keys := make([]string, 0, len(mp))
	for k := range mp {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	return keys
}

func (m *Model) usageOf(b *service.BatchView) batch.Usage {
	if u, ok := m.live[b.ID]; ok && (b.Running || b.Revising) {
		return u
	}
	return b.Usage
}

// costText: the cost of a batch, empty without a price.
func costText(u batch.Usage) string {
	if u.Cost <= 0 {
		return ""
	}
	return fmt.Sprintf("%.2f", u.Cost)
}

// doneLine: time, tokens and cost of the finished batch.
func (m *Model) doneLine(b service.BatchSummary) string {
	parts := []string{m.t("minutes", max(1, int(b.Updated.Sub(b.Created).Minutes())))}
	if n := b.Usage.In + b.Usage.Out; n > 0 {
		parts = append(parts, m.t("cost", (n+500)/1000))
	}
	if b.Usage.Cost > 0 {
		parts = append(parts, fmt.Sprintf("%.2f", b.Usage.Cost))
	}
	parts = append(parts, m.t("conformityNow", int(m.home.Stats.Conformity*percent+0.5)))
	return strings.Join(parts, " · ")
}

func (m *Model) viewDone() string {
	d := m.done
	c := d.Batch.Counts
	rounds := 0
	if m.batch != nil {
		for _, msg := range m.batch.Thread {
			if msg.Role == "user" {
				rounds++
			}
		}
	}
	box := lipgloss.NewStyle().Border(lipgloss.NormalBorder()).BorderForeground(m.st.p.accent).Padding(1, 3)
	content := strings.Join([]string{
		m.st.chipOK.Render("● " + m.t("doneTitle")),
		"",
		m.st.title.Render(d.Batch.Title),
		"",
		m.t("doneStats2", m.n("doneFiles", c.Files), c.Accepted, c.Rejected, m.n("rounds", rounds)),
		m.st.dim.Render(m.doneLine(d.Batch)),
		"",
		m.st.dim.Render(m.t("doneKeys")),
	}, "\n")
	return lipgloss.Place(m.w, m.bodyHeight(), lipgloss.Center, lipgloss.Center, box.Render(content))
}

func (m *Model) viewCompare() string {
	c := m.compare
	f := m.file
	if m.compareFile != nil {
		f = m.compareFile
	}
	if f == nil {
		return ""
	}
	title := m.t("compare", c.From, c.To)
	if m.compareTitle != "" {
		title = m.compareTitle + m.st.dim.Render("  (Esc)")
	}
	lines := []string{m.st.title.Render(title), ""}
	dl, _ := m.renderDiff(f, c.Rows, m.w, false)
	return strings.Join(append(lines, dl...), "\n")
}
