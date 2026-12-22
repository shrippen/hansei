package service

import (
	"fmt"
	"slices"
	"strings"
	"testing"

	"git.arianw.de/shrippen/hansei/core/batch"
	"git.arianw.de/shrippen/hansei/core/diff"
)

// flowFile has four changes in lines 2, 5, 8 and 11 of twelve.
func flowFile() *batch.File {
	var old, new []string
	for i := 1; i <= 12; i++ {
		line := fmt.Sprintf("Zeile %d", i)
		old = append(old, line)
		if i%3 == 2 {
			line += " neu"
		}
		new = append(new, line)
	}
	return &batch.File{Path: "a.md", Status: batch.FileOpen, Exists: true, Base: strings.Join(old, "\n") + "\n",
		Versions: []batch.Version{{N: 1, Content: strings.Join(new, "\n") + "\n"}}, Decisions: map[string]batch.Decision{}}
}

func TestNextHunk(t *testing.T) {
	f := flowFile()
	hunks := f.Diff().Hunks
	if len(hunks) != 4 {
		t.Fatalf("%d changes, want 4", len(hunks))
	}
	f.Decide(hunks[1].ID, batch.Accepted)
	f.Decide(hunks[2].ID, batch.Rejected)
	for _, c := range []struct{ after, want int }{{-1, 0}, {0, 3}, {1, 3}, {2, 3}, {3, 0}} {
		if got := nextHunk(f, c.after); got != c.want {
			t.Errorf("after %d comes %d, want %d", c.after, got, c.want)
		}
	}
	f.Decide(hunks[0].ID, batch.Accepted)
	f.Decide(hunks[3].ID, batch.Accepted)
	if got := nextHunk(f, 2); got != 2 {
		t.Errorf("none left: %d, want to stay at 2", got)
	}
}

func TestNextFile(t *testing.T) {
	b := &batch.Batch{Files: []*batch.File{
		{Path: "a.md", Status: batch.FileApplied}, {Path: "b.md", Status: batch.FileOpen}, {Path: "c.md", Status: batch.FileOpen}}}
	if got := firstFile(b); got != "b.md" {
		t.Errorf("first = %q", got)
	}
	if got := nextFile(b, "b.md"); got != "c.md" {
		t.Errorf("after b = %q", got)
	}
	if got := nextFile(b, "c.md"); got != "b.md" {
		t.Errorf("after c = %q", got)
	}
	b.Files[1].Status, b.Files[2].Status = batch.FileSkipped, batch.FileUndone
	if got := firstFile(b) + "|" + nextFile(b, "c.md"); got != "a.md|" {
		t.Errorf("nothing open: %q", got)
	}
	if got := firstFile(&batch.Batch{}); got != "" {
		t.Errorf("no file: %q", got)
	}
}

// shown draws the rows left when the given changes are folded: H a header, . a line of a
// change, - context.
func shown(rows []diff.Row, folds [][]int, folded ...int) string {
	out := ""
	for i, r := range rows {
		hidden := len(folds[i]) > 0
		for _, h := range folds[i] {
			hidden = hidden && slices.Contains(folded, h)
		}
		switch {
		case hidden:
		case r.Kind == diff.RowHunk:
			out += "H"
		case r.Hunk >= 0:
			out += "."
		default:
			out += "-"
		}
	}
	return out
}

func TestFolds(t *testing.T) {
	f := flowFile()
	rows := f.Diff().Rows(diff.ModeSplit, 1)
	view := func(states ...string) []HunkView {
		var out []HunkView
		for _, s := range states {
			out = append(out, HunkView{State: s})
		}
		return out
	}
	const yes, no, open = "accepted", "rejected", "pending"
	for _, c := range []struct {
		name   string
		hunks  []HunkView
		folded []int
		want   string
	}{
		{"nothing folded", view(open, open, open, open), nil, "-H.--H.--H.--H.-"},
		{"first folded: context above goes, below stays for the next", view(yes, open, open, open), []int{0}, "H--H.--H.--H.-"},
		{"neighbours with one decision share a header", view(yes, yes, open, open), []int{0, 1}, "H--H.--H.-"},
		{"different decisions keep both headers", view(yes, no, open, open), []int{0, 1}, "HH--H.--H.-"},
		{"the current one in between stays open", view(yes, yes, yes, open), []int{0, 2}, "H--H.--H--H.-"},
		{"all folded: one header", view(yes, yes, yes, yes), []int{0, 1, 2, 3}, "H"},
	} {
		if got := shown(rows, folds(rows, c.hunks), c.folded...); got != c.want {
			t.Errorf("%s: %s, want %s", c.name, got, c.want)
		}
	}

	if got := folds([]diff.Row{{Kind: diff.RowContext, Hunk: -1}}, nil); len(got) != 1 || len(got[0]) != 0 {
		t.Errorf("a file without changes folds: %v", got)
	}
}

// The views carry it: a finished file names the next file.
func TestDecideNamesNext(t *testing.T) {
	s, _ := open(t)
	sum, err := s.FromFinding("codename", "")
	if err != nil {
		t.Fatal(err)
	}
	b, _ := s.Batch(sum.ID)
	if len(b.Files) < 2 || b.First != b.Files[0].Path {
		t.Fatalf("first = %q of %d files", b.First, len(b.Files))
	}
	fv, _ := s.File(b.ID, b.First, "split", 3, false)
	if fv.First != 0 || len(fv.Folds) != len(fv.Rows) || fv.Hunks[0].Folded {
		t.Errorf("file view: first %d, %d folds for %d rows", fv.First, len(fv.Folds), len(fv.Rows))
	}
	res, err := s.DecideFile(b.ID, b.First, "accepted")
	if err != nil || res.NextFile != b.Files[1].Path {
		t.Errorf("next file = %q, %v; want %s", res.NextFile, err, b.Files[1].Path)
	}
}

// threeHunks stores a batch with one file and three changes far apart.
func threeHunks(t *testing.T, s *Service) *batch.Batch {
	t.Helper()
	lines := strings.Split(strings.Repeat("Zeile\n", 40), "\n")
	base := strings.Join(lines, "\n")
	for _, at := range []int{2, 20, 37} {
		lines[at] = "Neu"
	}
	f := &batch.File{Path: nextcloud, Base: base, Status: batch.FileOpen, Decisions: map[string]batch.Decision{}}
	f.AddVersion(batch.Version{Content: strings.Join(lines, "\n"), Author: batch.AuthorAI})
	b := &batch.Batch{ID: batch.NewID(), Status: batch.StatusReview, Files: []*batch.File{f}}
	s.store.Lock()
	defer s.store.Unlock()
	if err := s.store.Put(b); err != nil {
		t.Fatal(err)
	}
	return b
}

// A decision names the next open change after it, not the first open one of the file.
func TestDecideNamesNextHunk(t *testing.T) {
	s, _ := open(t)
	b := threeHunks(t, s)
	hunks := b.Files[0].Diff().Hunks
	res, err := s.Decide(b.ID, b.Files[0].Path, hunks[1].ID, "accepted", "")
	if err != nil || res.Next != 2 {
		t.Errorf("after change 2: next %d, %v; want index 2", res.Next, err)
	}
	_, _ = s.Decide(b.ID, b.Files[0].Path, hunks[1].ID, "pending", "")
	res, err = s.Decide(b.ID, b.Files[0].Path, hunks[2].ID, "accepted", "")
	if err != nil || res.Next != 0 {
		t.Errorf("after the last change: next %d, %v; want index 0", res.Next, err)
	}
}
