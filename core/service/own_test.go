package service

import (
	"math/rand"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"git.arianw.de/shrippen/hansei/core/batch"
	"git.arianw.de/shrippen/hansei/core/diff"
	"git.arianw.de/shrippen/hansei/core/vault"
)

const (
	ownNote  = "IT/Dienste/Eigenes.md"
	ownBase  = "# A\neins\n\n# B\nzwei\n\n# C\ndrei\n"
	ownOffer = "# A\nEINS\n\n# B\nZWEI\n\n# C\nDREI\n"
)

// propose puts a note in the vault and a batch with a proposal for it under review.
func propose(t *testing.T, base, offer string) (*Service, string, string) {
	t.Helper()
	s, c := open(t)
	full := filepath.Join(c.Vault, filepath.FromSlash(ownNote))
	if err := os.WriteFile(full, []byte(base), 0o644); err != nil {
		t.Fatal(err)
	}
	f := &batch.File{Path: ownNote, Base: base, BaseHash: vault.Hash(base), Exists: true, Status: batch.FileOpen}
	f.AddVersion(batch.Version{Content: offer, Author: batch.AuthorAI})
	b := &batch.Batch{ID: batch.NewID(), Title: "Eigenes", Status: batch.StatusReview, Files: []*batch.File{f}}
	s.store.Lock()
	defer s.store.Unlock()
	if err := s.store.Put(b); err != nil {
		t.Fatal(err)
	}
	return s, b.ID, full
}

// states joins the state of every change, top to bottom.
func states(t *testing.T, s *Service, id string) string {
	t.Helper()
	var out []string
	for _, h := range hunks(t, s, id) {
		out = append(out, h.State)
	}
	return strings.Join(out, " ")
}

func hunks(t *testing.T, s *Service, id string) []HunkView {
	t.Helper()
	fv, err := s.File(id, ownNote, "split", 3, true)
	if err != nil {
		t.Fatal(err)
	}
	return fv.Hunks
}

func content(t *testing.T, full string) string {
	t.Helper()
	raw, err := os.ReadFile(full)
	if err != nil {
		t.Fatal(err)
	}
	return string(raw)
}

// Editing one change decides only that one: the others are neither accepted nor written.
func TestEditDecidesOnlyItself(t *testing.T) {
	s, id, full := propose(t, ownBase, ownOffer)
	hs := hunks(t, s, id)
	if _, err := s.Decide(id, ownNote, hs[2].ID, "rejected", "falsch"); err != nil {
		t.Fatal(err)
	}
	if _, err := s.EditHunk(id, ownNote, hs[0].ID, "meins"); err != nil {
		t.Fatal(err)
	}
	if got := states(t, s, id); got != "accepted pending rejected" {
		t.Errorf("states %q", got)
	}
	if got := hunks(t, s, id)[2].Rejected; got != "falsch" {
		t.Errorf("reason %q", got)
	}
	if _, err := s.DecideFile(id, ownNote, "rejected"); err != nil {
		t.Fatal(err)
	}
	if got := content(t, full); got != strings.Replace(ownBase, "eins", "meins", 1) {
		t.Errorf("note %q", got)
	}
}

// The same for the whole proposal in your editor.
func TestEditFileDecidesOnlyYours(t *testing.T) {
	for _, c := range []struct{ name, offer, text, want string }{
		{"change", ownOffer, strings.Replace(ownOffer, "ZWEI", "meins", 1), "pending pending pending"},
		{"far away", "# A\neins\n\n# B\nzwei\n\n# C\nDREI\n", "# A\nmeins\n\n# B\nzwei\n\n# C\nDREI\n", "accepted pending"},
		{"around a deletion", "# A\neins\n\nzwei\n\n# C\ndrei\n", "# A\neins!\nzwei!\n\n# C\ndrei\n", "pending"},
		{"partly back", "# A\nKURZ\n\n# C\ndrei\n", "# A\neins\n\n# C\ndrei\n", "pending"},
		{"taken out, not back", "# A\nKURZ\n\n# C\ndrei\n", "# A\n\n# C\ndrei\n", "pending"},
		{"elsewhere", ownOffer, strings.Replace(ownOffer, "# C", "# Meins", 1), "pending pending pending"},
		{"new line", ownOffer, "oben\n" + ownOffer, "accepted pending pending pending"},
		{"taken out", ownOffer, strings.Replace(ownOffer, "ZWEI", "zwei", 1), "pending pending"},
		{"inside", "# A\nEINS\nzusatz\n\n# B\nzwei\n\n# C\ndrei\n", "# A\nEINS\nmeins\nzusatz\n\n# B\nzwei\n\n# C\ndrei\n", "pending"},
		{"part of it", "# A\nEINS\nzusatz\n\n# B\nzwei\n\n# C\ndrei\n", "# A\nmeins\nzusatz\n\n# B\nzwei\n\n# C\ndrei\n", "pending"},
		{"falls apart", "# A\nX\nY\nZ\nzwei\n\n# C\ndrei\n", "# A\nX\n\nZ\nzwei\n\n# C\ndrei\n", "pending pending"},
		{"next to it", ownOffer, strings.Replace(ownOffer, "EINS\n", "EINS\nmeins\n", 1), "pending pending pending"},
	} {
		t.Run(c.name, func(t *testing.T) {
			s, id, _ := propose(t, ownBase, c.offer)
			if _, err := s.EditFile(id, ownNote, c.text); err != nil {
				t.Fatal(err)
			}
			if got := states(t, s, id); got != c.want {
				t.Errorf("states %q, want %q", got, c.want)
			}
		})
	}
}

// Two equal changes: the number in the ID moves up when the first one is edited, and the
// decision on the first must not land on the second.
func TestEditKeepsEqualChangesApart(t *testing.T) {
	s, id, _ := propose(t, "x\neins\ny\nx\neins\ny\n", "x\nEINS\ny\nx\nEINS\ny\n")
	first := hunks(t, s, id)[0].ID
	if _, err := s.Decide(id, ownNote, first, "accepted", ""); err != nil {
		t.Fatal(err)
	}
	if _, err := s.EditHunk(id, ownNote, first, "meins"); err != nil {
		t.Fatal(err)
	}
	if got := states(t, s, id); got != "accepted pending" {
		t.Errorf("states %q", got)
	}
}

// What you wrote into the note since stays: reviewing again proposes only the AI's changes.
func TestReopenKeepsYourText(t *testing.T) {
	s, id, full := propose(t, ownBase, ownOffer)
	if _, err := s.Decide(id, ownNote, hunks(t, s, id)[0].ID, "rejected", "falsch"); err != nil {
		t.Fatal(err)
	}
	if _, err := s.DecideFile(id, ownNote, "rejected"); err != nil {
		t.Fatal(err)
	}
	mine := "Einleitung\n\n" + ownBase + "\nvon mir\n"
	if err := os.WriteFile(full, []byte(mine), 0o644); err != nil {
		t.Fatal(err)
	}
	if _, err := s.Reopen(id, ownNote); err != nil {
		t.Fatal(err)
	}
	if _, err := s.DecideFile(id, ownNote, "accepted"); err != nil {
		t.Fatal(err)
	}
	if got := hunks(t, s, id)[0].Rejected; got != "" {
		t.Errorf("accepted, but still rejected for %q", got)
	}
	want := "Einleitung\n\n" + ownOffer + "\nvon mir\n"
	if got := content(t, full); got != want {
		t.Errorf("note %q, want %q", got, want)
	}
}

// A change that no longer fits is said, not turned into a proposal against your text.
func TestReopenConflict(t *testing.T) {
	s, id, full := propose(t, ownBase, ownOffer)
	if _, err := s.DecideFile(id, ownNote, "rejected"); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(full, []byte("# Ganz anders\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	_, err := s.Reopen(id, ownNote)
	if err == nil {
		t.Errorf("opened: %s", states(t, s, id))
	} else if !strings.Contains(err.Error(), "neuen Auftrag") {
		t.Errorf("no way on: %v", err)
	}
	if f, _ := status(t, s, id); f != batch.FileSkipped {
		t.Errorf("file %s", f)
	}
}

// Whatever the texts look like: what counts as accepted after an edit is your text for that
// change and nothing else, or nothing at all. Few different lines make the diff realign.
func TestEditAcceptsNothingElse(t *testing.T) {
	rnd := rand.New(rand.NewSource(1))
	text := func(most int) string {
		var b strings.Builder
		for range rnd.Intn(most + 1) {
			b.WriteString(string(rune('a'+rnd.Intn(3))) + "\n")
		}
		return b.String()
	}
	for range 20000 {
		base, offer, own := text(9), text(9), text(3)
		f := &batch.File{Base: base, BaseHash: vault.Hash(base)}
		f.AddVersion(batch.Version{Content: offer})
		before := f.Diff()
		if len(before.Hunks) == 0 {
			continue
		}
		target := before.Hunks[rnd.Intn(len(before.Hunks))]
		var lines []string
		if own != "" {
			lines = strings.Split(strings.TrimSuffix(own, "\n"), "\n")
		}
		with := func(others func(diff.Hunk) []string) string {
			return before.ApplyWith(func(h diff.Hunk) []string {
				if h.ID == target.ID {
					return lines
				}
				return others(h)
			})
		}

		f.AddVersion(batch.Version{Content: with(func(h diff.Hunk) []string { return h.NewLines })})
		decideOwn(f, before, []ownEdit{{from: target.NewStart, to: target.NewStart + len(target.NewLines), lines: len(lines), hunk: target.ID}})
		got := f.Diff().Apply(func(h diff.Hunk) bool { return f.Decision(h.ID) == batch.Accepted })
		if want := with(func(h diff.Hunk) []string { return h.OldLines }); got != want && got != base {
			t.Fatalf("base %q, offer %q, own %q: accepted %q, want %q", base, offer, own, got, want)
		}
	}
}

// However you edit the whole proposal: rejecting what is open afterwards leaves no line of the
// AI (capitals) in the note, and none of yours is missing that only the AI took out.
func TestEditFileAcceptsNothingOfTheAI(t *testing.T) {
	rnd := rand.New(rand.NewSource(1))
	mix := func(lines []string, letters string) []string {
		var out []string
		for _, l := range lines {
			switch rnd.Intn(5) {
			case 0: // taken out
			case 1:
				out = append(out, string(letters[rnd.Intn(len(letters))]))
			case 2:
				out = append(out, l, string(letters[rnd.Intn(len(letters))]))
			default:
				out = append(out, l)
			}
		}
		return out
	}
	text := func(lines []string) string { return strings.Join(lines, "\n") + "\n" }
	for _, note := range []string{"abcabcabc", "abcdefghi"} { // equal lines, and each line once
		for range 20000 {
			base := strings.Split(note, "")
			offer := mix(base, "ABC")
			f := &batch.File{Base: text(base), BaseHash: vault.Hash(text(base))}
			f.AddVersion(batch.Version{Content: text(offer)})
			before, own := f.Diff(), text(mix(offer, "abcx"))
			f.AddVersion(batch.Version{Content: own})
			decideOwn(f, before, ownEdits(text(offer), own))
			got := f.Diff().Apply(func(h diff.Hunk) bool { return f.Decision(h.ID) == batch.Accepted })
			lost := ""
			for _, l := range base {
				if note == "abcdefghi" && !strings.Contains(text(offer), l) && !strings.Contains(got, l) {
					lost += l
				}
			}
			if strings.ContainsAny(got, "ABC") || lost != "" {
				t.Fatalf("offer %q, own %q: written %q, lost %q", text(offer), own, got, lost)
			}
		}
	}
}
