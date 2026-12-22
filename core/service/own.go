package service

import (
	"slices"
	"strings"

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

// replaces reports whether nothing of the AI's text for a change is left. If you edited only
// some of its lines, the rest is still the AI's and needs your decision.
func (e ownEdit) replaces(h diff.Hunk) bool {
	start, end := h.NewStart, h.NewStart+len(h.NewLines)
	if start == end { // it only deletes: there is no line to replace, so edit around the place
		return e.hunk == h.ID || e.from < start && start < e.to
	}
	return e.hunk == h.ID || e.from <= start && end <= e.to
}

// decideOwn sets the decisions after your own edit: what you wrote counts as accepted, except
// where it meets a change of the AI (meetsOffer); every change you did not touch keeps its
// state. If a change is neither replaced nor still there as
// it was (you edited a part of it or your text ran into it), yours and the AI's are mixed: all
// new changes stay open.
//
//	before:  A pending   B rejected   C pending      you edit A
//	after:   A' accepted B rejected   C pending
func decideOwn(f *batch.File, before *diff.Result, edits []ownEdit) {
	after := f.Diff().Hunks
	from := make(map[string]string, len(after)) // new ID → the ID it had before
	mixed := false
	for _, old := range before.Hunks {
		if slices.ContainsFunc(edits, func(e ownEdit) bool { return e.replaces(old) }) {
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
		case mixed || meetsOffer(h, before, edits):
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

// meetsOffer reports whether a new change meets one of the AI's: it has a line the AI offered,
// or takes out one the AI wanted out. If you edited one change by itself, its whole text is
// yours.
func meetsOffer(h diff.Hunk, before *diff.Result, edits []ownEdit) bool {
	if slices.ContainsFunc(edits, func(e ownEdit) bool { return e.hunk != "" }) {
		return false
	}
	return slices.ContainsFunc(before.Hunks, func(old diff.Hunk) bool {
		sameLines := h.OldStart < old.OldStart+len(old.OldLines) && old.OldStart < h.OldStart+len(h.OldLines)
		return sameLines || share(h.OldLines, old.OldLines) || share(h.NewLines, old.NewLines)
	})
}

// share reports whether two texts have a line in common; empty ones say nothing.
func share(a, b []string) bool {
	return slices.ContainsFunc(a, func(line string) bool {
		return strings.TrimSpace(line) != "" && slices.Contains(b, line)
	})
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
