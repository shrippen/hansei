package tui

import (
	"strings"
	"testing"

	"git.arianw.de/shrippen/hansei/core/diff"
	"git.arianw.de/shrippen/hansei/core/service"
)

// Folded neighbours share one header; the change you stand on is always open.
func TestFoldedNeighbours(t *testing.T) {
	m := New(nil, "de", "kante")
	f := &service.FileView{Mode: "split"}
	for i := range 3 {
		f.Hunks = append(f.Hunks, service.HunkView{State: "accepted", Folded: true})
		f.Rows = append(f.Rows, diff.Row{Kind: diff.RowHunk, Hunk: i}, diff.Row{Kind: diff.RowInsert, Hunk: i, NewNo: i + 1})
	}
	f.Hunks[1].Feedback = 2 // seen in the shared header
	f.Folds = [][]int{{}, {0}, {0, 1}, {1}, {1, 2}, {2}}

	m.hunk = 2
	lines, at := m.renderDiff(f, f.Rows, 80, true)
	if out := strings.Join(lines, "\n"); !strings.Contains(out, "Änderungen 1–2/3 · ◆2") || !strings.Contains(out, "Änderung 3/3") || len(lines) != 3 {
		t.Errorf("at 3:\n%s", out)
	}
	if at[0] != 0 || at[1] != noHeader || at[2] != 1 {
		t.Errorf("headers at %v", at)
	}

	m.hunk = 1
	if lines, _ := m.renderDiff(f, f.Rows, 80, true); len(lines) != 4 {
		t.Errorf("at 2:\n%s", strings.Join(lines, "\n"))
	}
}
