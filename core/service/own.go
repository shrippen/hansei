package service

import (
	"slices"

	"git.arianw.de/shrippen/hansei/core/batch"
	"git.arianw.de/shrippen/hansei/core/diff"
)

// ownEdit is one place of the proposal you replaced: its lines [from, to) became lines new ones.
type ownEdit struct {
	from, to, lines int
	hunk            string // the change you edited, if you edited one by itself
}

// ownEdits finds what you changed in the whole proposal.
func ownEdits(proposal, content string) []ownEdit {
	var out []ownEdit
	for _, h := range diff.Compare(proposal, content).Hunks {
		out = append(out, ownEdit{from: h.OldStart, to: h.OldStart + len(h.OldLines), lines: len(h.NewLines)})
	}
	return out
}

// reaches reports whether the edit goes into a change. Beside a change, or where it only
// deletes lines, does not count.
func (e ownEdit) reaches(h diff.Hunk) bool {
	return e.hunk == h.ID || e.from < h.NewStart+len(h.NewLines) && h.NewStart < e.to
}

// decideOwn sets the decisions after your own edit: what you wrote counts as accepted, every
// change you did not touch keeps its state. If an untouched change did not come through at
// its place (your text ran into it), nobody can tell yours from the AI's: all new changes
// stay open.
//
//	before:  A pending   B rejected   C pending      you edit A
//	after:   A' accepted B rejected   C pending
func decideOwn(f *batch.File, before *diff.Result, edits []ownEdit) {
	after := f.Diff().Hunks
	from := make(map[string]string, len(after)) // new ID → the ID it had before
	mixed := false
	for _, old := range before.Hunks {
		if slices.ContainsFunc(edits, func(e ownEdit) bool { return e.reaches(old) }) {
			continue
		}
		want := moved(old, edits)
		at := slices.IndexFunc(after, func(h diff.Hunk) bool { return sameChange(h, want) })
		if at < 0 {
			mixed = true
			continue
		}
		from[after[at].ID] = old.ID
	}

	// Read all states first: equal changes swap their numbered IDs.
	states, reasons := map[string]batch.Decision{}, map[string]string{}
	for _, h := range after {
		old, kept := from[h.ID]
		switch {
		case kept:
			states[h.ID], reasons[h.ID] = f.Decision(old), f.Reasons[old]
		case mixed:
			states[h.ID] = batch.Pending
		default:
			states[h.ID] = batch.Accepted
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

// moved is a change at the line your edits above push it to.
func moved(h diff.Hunk, edits []ownEdit) diff.Hunk {
	start := h.NewStart
	for _, e := range edits {
		if e.to <= start {
			h.NewStart += e.lines - (e.to - e.from)
		}
	}
	return h
}

// sameChange compares by place and text; the ID alone does not tell equal changes apart.
func sameChange(a, b diff.Hunk) bool {
	return a.OldStart == b.OldStart && a.NewStart == b.NewStart &&
		slices.Equal(a.OldLines, b.OldLines) && slices.Equal(a.NewLines, b.NewLines)
}
