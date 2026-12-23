package service

import (
	"git.arianw.de/shrippen/hansei/core/batch"
	"git.arianw.de/shrippen/hansei/core/i18n"
)

// Import reads new folders from the old review-queue/.
func (s *Service) Import() (int, error) {
	if s.cfg.ImportQueue == "" {
		return 0, nil
	}
	s.store.Lock()
	defer s.store.Unlock()
	known := map[string]bool{}
	for _, b := range s.store.All() {
		if b.ImportDir != "" {
			known[b.ImportDir] = true
		}
	}
	found, err := batch.LegacyBatches(s.cfg.ImportQueue, s.vault.Read, known)
	if err != nil {
		return 0, err
	}
	for _, b := range found {
		b.Summary = i18n.T(s.lang, "importSummary")
		if err := s.store.Put(b); err != nil {
			return 0, err
		}
		s.publish(Event{Kind: EventBatch, Batch: b.ID})
	}
	return len(found), nil
}
