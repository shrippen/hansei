package service

import (
	"git.arianw.de/shrippen/hansei/core/batch"
	"git.arianw.de/shrippen/hansei/core/diff"
)

// The order of a review: what comes first, what comes next, what folds away. The front ends
// only add what is on their screen: the current change and what you opened by hand.

// firstFile is the file to show when a batch opens: the first open one, else the first.
func firstFile(b *batch.Batch) string {
	if next := nextFile(b, ""); next != "" {
		return next
	}
	if len(b.Files) == 0 {
		return ""
	}
	return b.Files[0].Path
}

// nextFile is the first open file other than the one just finished, "" if none is left.
func nextFile(b *batch.Batch, after string) string {
	for _, f := range b.Files {
		if f.Path != after && f.Status == batch.FileOpen {
			return f.Path
		}
	}
	return ""
}

// nextHunk is the index of the next open change after the given one. It starts over at the
// top; with none left it stays. Example: open are 0 and 3; after 1 comes 3, after 3 comes 0.
func nextHunk(f *batch.File, after int) int {
	hunks := f.Diff().Hunks
	for i := 1; i <= len(hunks); i++ {
		j := (after + i) % len(hunks)
		if f.Decision(hunks[j].ID) == batch.Pending {
			return j
		}
	}
	return max(0, after)
}

// folds says per row with which changes it folds away: the row is hidden when all of them
// are folded. An empty list never hides.
//
//	context          folds with change 0
//	header 0         stays
//	  lines of 0     fold with change 0
//	context          folds with 0 and 1
//	header 1         folds with 0 and 1 when both have the same decision: one header for both
func folds(rows []diff.Row, hunks []HunkView) [][]int {
	out := make([][]int, len(rows))
	last := -1
	open := 0 // first row whose following change is not known yet
	for i, r := range rows {
		out[i] = []int{}
		if last >= 0 {
			out[i] = append(out[i], last)
		}
		switch {
		case r.Kind == diff.RowHunk:
			for ; open < i; open++ {
				if rows[open].Hunk < 0 {
					out[open] = append(out[open], r.Hunk)
				}
			}
			if last >= 0 && hunks[last].State == hunks[r.Hunk].State {
				out[i] = append(out[i], r.Hunk)
			} else {
				out[i] = []int{}
			}
			last = r.Hunk
		case r.Hunk >= 0:
			out[i] = []int{r.Hunk}
		}
	}
	return out
}
