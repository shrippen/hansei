package service

import (
	"git.arianw.de/shrippen/hansei/core/batch"
)

// Home returns the start page data.
func (s *Service) Home() (HomeView, error) {
	fv := s.findings(false)
	h := HomeView{Findings: fv.Summary, Titles: fv.Titles, Notes: fv.Notes, Open: fv.Open, Checked: fv.Checked, Andon: fv.Andon}
	h.Stats = s.stats.Summary(s.opts.Now(), fv.Conformity)
	if h.Stats.Spark == nil {
		h.Stats.Spark, h.Stats.SparkDays = []float64{}, []string{}
	}

	h.Costs, h.MonthLimit = s.monthCosts()
	h.Update = s.newRelease()

	s.store.Lock()
	defer s.store.Unlock()
	for _, b := range s.store.All() {
		col := b.Column()
		if col != batch.ColumnReview && col != batch.ColumnFeedback {
			continue
		}
		h.Waiting++
		c := b.Counts()
		h.WaitingHunks += c.Hunks - c.Accepted - c.Rejected
		if h.Next == nil && col == batch.ColumnReview {
			sum := s.summary(b)
			h.Next = &sum
		}
	}
	return h, nil
}
