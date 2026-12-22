package service

import (
	"context"
	"strings"
	"testing"
	"time"

	"git.arianw.de/shrippen/hansei/core/batch"
	"git.arianw.de/shrippen/hansei/core/config"
	"git.arianw.de/shrippen/hansei/core/llm"
	"git.arianw.de/shrippen/hansei/core/stats"
	"git.arianw.de/shrippen/hansei/core/testvault"
)

// paid is the script model with a meter: every run uses one million input tokens, in two
// turns, and does its work in between.
type paid struct{ llm.Provider }

func (p paid) Run(ctx context.Context, req llm.Request) (llm.Result, error) {
	half, full := llm.Usage{In: perMillion / 2}, llm.Usage{In: perMillion}
	req.OnEvent(llm.Event{Kind: llm.EventUsage, Usage: half})
	if err := ctx.Err(); err != nil {
		return llm.Result{Usage: half}, err
	}
	res, err := p.Provider.Run(ctx, req)
	req.OnEvent(llm.Event{Kind: llm.EventUsage, Usage: full})
	res.Usage = full
	return res, err
}

// openPaid opens a service whose provider "script" costs 2 € per run.
func openPaid(t *testing.T, limit float64) *Service {
	t.Helper()
	c := testvault.New(t)
	c.Providers = []config.Provider{
		{Name: "script", Kind: "script", Model: "script", PriceIn: 2, Currency: "EUR"},
		{Name: "frei", Kind: "script", Model: "script"},
	}
	c.Provider, c.MonthLimit = "script", limit
	now := time.Date(2026, 12, 22, 12, 0, 0, 0, time.Local)
	s, err := Open(c, Options{DataDir: t.TempDir(), Lang: "de", Now: func() time.Time { return now }, Providers: func(p config.Provider) (llm.Provider, error) {
		return paid{llm.NewScript(p.Name, scriptModel)}, nil
	}})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(s.Close)
	return s
}

func home(t *testing.T, s *Service) HomeView {
	t.Helper()
	h, err := s.Home()
	if err != nil {
		t.Fatal(err)
	}
	return h
}

func TestMonthCosts(t *testing.T) {
	s := openPaid(t, 0)
	if h := home(t, s); len(h.Costs) != 0 {
		t.Errorf("costs before the first run: %+v", h.Costs)
	}
	// Last month and another currency stay apart.
	if err := s.stats.Seed(map[string]stats.Day{
		"2026-11-30": {Costs: map[string]float64{eur: 50}},
		"2026-12-01": {Costs: map[string]float64{eur: 1, usd: 7}},
	}); err != nil {
		t.Fatal(err)
	}
	sum, err := s.Task(TaskInput{Instruction: "Secrets raus"})
	if err != nil {
		t.Fatal(err)
	}
	if b := wait(t, s, sum.ID); b.Usage.Cost != 2 {
		t.Errorf("batch cost %v, want 2", b.Usage.Cost)
	}

	h := home(t, s)
	if len(h.Costs) != 2 || h.Costs[0].Currency != eur || h.Costs[0].Sum != 3 || h.Costs[1].Sum != 7 {
		t.Fatalf("costs %+v", h.Costs)
	}
	if d := h.Costs[0].Days; len(d) != 22 || d[0] != 1 || d[21] != 2 {
		t.Errorf("days %v", d)
	}
	if len(s.live) != 0 {
		t.Errorf("finished run still counts as running: %v", s.live)
	}
}

// The month has reached the limit: no run starts, no batch appears. A provider without a
// price still works.
func TestMonthLimitRefusesRun(t *testing.T) {
	s := openPaid(t, 4)
	if err := s.stats.Seed(map[string]stats.Day{"2026-12-01": {Costs: map[string]float64{eur: 4}}}); err != nil {
		t.Fatal(err)
	}
	if _, err := s.Task(TaskInput{Instruction: "Secrets raus"}); err == nil || !strings.Contains(err.Error(), "4.00 von 4.00 EUR") {
		t.Errorf("error %v", err)
	}
	if n := len(s.store.All()); n != 0 {
		t.Errorf("%d batches after a refused run", n)
	}

	sum, err := s.Task(TaskInput{Instruction: "Secrets raus", Provider: "frei"})
	if err != nil {
		t.Fatal(err)
	}
	if b := wait(t, s, sum.ID); b.Status != string(batch.StatusReview) {
		t.Errorf("free provider: %s %s", b.Status, b.Error)
	}
}

// Feedback over the limit is kept, with the reason; only the run is refused.
func TestMonthLimitRefusesFeedback(t *testing.T) {
	s := openPaid(t, 2.5)
	sum, err := s.Task(TaskInput{Instruction: "Secrets raus"})
	if err != nil {
		t.Fatal(err)
	}
	wait(t, s, sum.ID)
	if err := s.stats.Spent(s.opts.Now(), eur, 1); err != nil {
		t.Fatal(err)
	}
	if _, err := s.Feedback(FeedbackInput{Batch: sum.ID, Text: "Borg"}); err == nil {
		t.Error("no error")
	}
	b := wait(t, s, sum.ID)
	if b.Revising || b.Usage.Cost != 2 {
		t.Errorf("revising %v, cost %v", b.Revising, b.Usage.Cost)
	}
	n := len(b.Thread)
	if n < 2 || b.Thread[n-2].Text != "Borg" || !strings.Contains(b.Thread[n-1].Text, "Monatsgrenze") {
		t.Errorf("thread %+v", b.Thread)
	}
}

// A run that reaches the limit on the way stops there, and what it used counts.
func TestMonthLimitStopsRun(t *testing.T) {
	s := openPaid(t, 1)
	sum, err := s.Task(TaskInput{Instruction: "Secrets raus"})
	if err != nil {
		t.Fatal(err)
	}
	b := wait(t, s, sum.ID)
	if b.Status != string(batch.StatusFailed) || !strings.Contains(b.Error, "Monatsgrenze") {
		t.Errorf("%s %q", b.Status, b.Error)
	}
	if h := home(t, s); h.Costs[0].Sum != 1 || h.MonthLimit != 1 {
		t.Errorf("%+v", h.Costs)
	}
}

// A rule whose run is refused is still offered.
func TestMonthLimitKeepsSuggestion(t *testing.T) {
	s := openPaid(t, 2.5)
	sum, err := s.Task(TaskInput{Instruction: "Secrets raus"})
	if err != nil {
		t.Fatal(err)
	}
	wait(t, s, sum.ID)
	b, err := s.store.Get(sum.ID)
	if err != nil {
		t.Fatal(err)
	}
	b.Suggestions = []batch.Suggestion{{ID: "s1", Text: "Borg statt Restic", Status: batch.SuggestionOpen}}
	if err := s.stats.Spent(s.opts.Now(), eur, 1); err != nil {
		t.Fatal(err)
	}
	if _, err := s.Suggestion(sum.ID, "s1", true); err == nil || !strings.Contains(err.Error(), "Monatsgrenze") {
		t.Errorf("error %v", err)
	}
	if v, _ := s.Batch(sum.ID); v.Suggestions[0].Status != batch.SuggestionOpen {
		t.Errorf("suggestion is %s", v.Suggestions[0].Status)
	}
}
