package service

import (
	"context"
	"errors"

	"git.arianw.de/shrippen/hansei/core/config"
	"git.arianw.de/shrippen/hansei/core/i18n"
	"git.arianw.de/shrippen/hansei/core/llm"
	"git.arianw.de/shrippen/hansei/core/stats"
)

const (
	usd = "USD"
	eur = "EUR"
)

// AI costs of the month and their limit. Every run passes three points:
//
//	start   withinLimit   refuses the run once the month has reached the limit
//	turns   watchCost     stops the run when it reaches the limit on the way
//	end     recordCost    adds the run to today
//
// Prices come from the settings only. A provider without a price costs nothing here, and
// currencies are never converted: the limit holds for each of them.

// liveCost is what a running AI task cost so far.
type liveCost struct {
	currency string
	cost     float64
}

// currencyCode maps the spellings the settings allow to one code, e.g. "$" → "USD".
func currencyCode(c string) string {
	switch c {
	case "", "$":
		return usd
	case "€":
		return eur
	}
	return c
}

// priceOf returns the configured provider with its prices, or nil.
func (s *Service) priceOf(prov llm.Provider) *config.Provider {
	if prov == nil {
		return nil
	}
	s.cfgMu.Lock()
	defer s.cfgMu.Unlock()
	if pc, ok := s.cfg.ProviderByName(prov.Name()); ok {
		return &pc
	}
	return nil
}

func (s *Service) monthLimit() float64 {
	s.cfgMu.Lock()
	defer s.cfgMu.Unlock()
	return s.cfg.MonthLimit
}

// costOf is the price of u with its currency; 0 without a configured price.
func (s *Service) costOf(prov llm.Provider, u llm.Usage) liveCost {
	pc := s.priceOf(prov)
	if pc == nil {
		return liveCost{}
	}
	return liveCost{currency: currencyCode(pc.Currency), cost: (float64(u.In)*pc.PriceIn + float64(u.Out)*pc.PriceOut) / perMillion}
}

// spent is the month's sum in a currency, finished runs and running ones.
func (s *Service) spent(currency string) float64 {
	sum := 0.0
	for _, m := range s.stats.Month(s.opts.Now()) {
		if m.Currency == currency {
			sum = m.Sum
		}
	}
	s.runMu.Lock()
	defer s.runMu.Unlock()
	for _, l := range s.live {
		if l.currency == currency {
			sum += l.cost
		}
	}
	return sum
}

// limitReached is the error for a currency whose month is used up, or nil.
func (s *Service) limitReached(currency string) error {
	limit := s.monthLimit()
	if limit <= 0 {
		return nil
	}
	if sum := s.spent(currency); sum >= limit {
		return errors.New(i18n.T(s.lang, "monthLimit", sum, limit, currency))
	}
	return nil
}

// withinLimit refuses a run of a provider that costs money once the limit is reached.
func (s *Service) withinLimit(prov llm.Provider) error {
	pc := s.priceOf(prov)
	if pc == nil || pc.PriceIn <= 0 && pc.PriceOut <= 0 {
		return nil
	}
	return s.limitReached(currencyCode(pc.Currency))
}

// watchCost notes what a running task used so far, stops it at the limit and returns its cost.
func (s *Service) watchCost(id string, prov llm.Provider, u llm.Usage) float64 {
	c := s.costOf(prov, u)
	if c.cost <= 0 {
		return 0
	}
	s.runMu.Lock()
	s.live[id] = c
	s.runMu.Unlock()
	if err := s.limitReached(c.currency); err != nil {
		s.cancel(id, err)
	}
	return c.cost
}

// recordCost adds a finished run to today and returns its cost.
func (s *Service) recordCost(id string, prov llm.Provider, u llm.Usage) float64 {
	c := s.costOf(prov, u)
	s.runMu.Lock()
	delete(s.live, id) // from here on the run counts as finished, not twice
	s.runMu.Unlock()
	if c.cost > 0 {
		s.reportHistory(s.stats.Spent(s.opts.Now(), c.currency, c.cost))
	}
	return c.cost
}

// monthCosts is what the start page shows: with a limit there is always an entry, also
// before the first run of the month.
func (s *Service) monthCosts() ([]stats.MonthCost, float64) {
	now, limit := s.opts.Now(), s.monthLimit()
	costs := s.stats.Month(now)
	if len(costs) > 0 || limit <= 0 {
		return costs, limit
	}
	s.cfgMu.Lock()
	pc, _ := s.cfg.ProviderByName(s.cfg.Provider)
	s.cfgMu.Unlock()
	return []stats.MonthCost{{Currency: currencyCode(pc.Currency), Days: make([]float64, now.Day())}}, limit
}

// stopReason replaces the bare "context canceled" of a run that Hansei stopped by its reason.
func stopReason(ctx context.Context, err error) error {
	if cause := context.Cause(ctx); err != nil && cause != nil {
		return cause
	}
	return err
}
