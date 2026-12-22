package service

import (
	"slices"

	"git.arianw.de/shrippen/hansei/core/batch"
	"git.arianw.de/shrippen/hansei/core/diff"
)

// ownEdit is your text in place of one change: the change and how many lines you wrote.
type ownEdit struct {
	hunk  diff.Hunk
	lines int
}

// decideOwn sets the decisions after your own edit. A change that is still there keeps its
// state. Your text for one change counts as accepted; if it ran into another one, nobody can
// tell yours from the AI's and everything new stays open. After an edit of the whole note
// (edit is nil) everything new stays open too: the text does not say which lines you mean.
//
//	before:  A pending   B rejected   C pending      you edit A
//	after:   A' accepted B rejected   C pending
func decideOwn(f *batch.File, before *diff.Result, edit *ownEdit) {
	after := f.Diff().Hunks
	from := make(map[string]string, len(after)) // new ID → the ID it had before
	fresh := batch.Pending
	if edit != nil {
		fresh = batch.Accepted
	}
	for _, old := range before.Hunks {
		if edit != nil && old.ID == edit.hunk.ID {
			continue
		}
		at := slices.IndexFunc(after, func(h diff.Hunk) bool { return sameChange(h, old) })
		if at >= 0 {
			from[after[at].ID] = old.ID
		}
		if at < 0 || edit != nil && after[at].NewStart != edit.moved(old) {
			fresh = batch.Pending
		}
	}

	// Read all states first: equal changes swap their numbered IDs.
	states, reasons := map[string]batch.Decision{}, map[string]string{}
	for _, h := range after {
		states[h.ID] = fresh
		if old, kept := from[h.ID]; kept {
			states[h.ID], reasons[h.ID] = f.Decision(old), f.Reasons[old]
		}
	}
	for id, d := range states {
		f.Decide(id, d)
		delete(f.Reasons, id)
		if reasons[id] != "" {
			f.Reasons[id] = reasons[id]
		}
	}
}

// moved is the line of the new text where another change must start after your edit.
func (e *ownEdit) moved(h diff.Hunk) int {
	if h.NewStart < e.hunk.NewStart {
		return h.NewStart
	}
	return h.NewStart + e.lines - len(e.hunk.NewLines)
}

// sameChange compares by place and text; the ID alone does not tell equal changes apart.
func sameChange(a, b diff.Hunk) bool {
	return a.OldStart == b.OldStart && slices.Equal(a.OldLines, b.OldLines) && slices.Equal(a.NewLines, b.NewLines)
}
