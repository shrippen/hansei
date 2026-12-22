package service

import (
	"context"
	"errors"
	"reflect"
	"sync/atomic"
	"time"

	"git.arianw.de/shrippen/hansei/core/andon"
	"git.arianw.de/shrippen/hansei/core/batch"
	"git.arianw.de/shrippen/hansei/core/config"
	"git.arianw.de/shrippen/hansei/core/i18n"
	"git.arianw.de/shrippen/hansei/core/secrets"
)

// The state for Andon follows the batches:
//
//	start, batch changed, conformity changed ─► wake ─► wait a moment ─► send if it differs
//
// What could not be sent goes out with the next change. Nothing is written to the vault.

// sendDelay gathers changes that come together, e.g. a file accepted hunk by hunk; Andon
// takes at most 60 states a minute. Tests shorten it.
var sendDelay = 2 * time.Second

const lastSend = 3 * time.Second // how long closing waits for Andon

// stateSender is the clock and memory of the sending.
type stateSender struct {
	wake    chan struct{}
	changed atomic.Bool // a batch changed since the last sending; closing may not lose it

	ctx  context.Context // ends after the runs, so their end is sent too
	stop context.CancelFunc
	done chan struct{}

	// What Andon has, and where it was sent; only the sending goroutine uses them.
	sent *andon.State
	hook string
}

// wakeAndon asks for a look at the state; it never waits.
func (s *Service) wakeAndon() {
	select {
	case s.sender.wake <- struct{}{}:
	default: // a look is due anyway
	}
}

// sendStates runs until Close.
func (s *Service) sendStates() {
	defer close(s.sender.done)
	for {
		select {
		case <-s.sender.ctx.Done():
			s.sendLast()
			return
		case <-s.sender.wake:
		}
		select {
		case <-s.sender.ctx.Done():
			s.sendLast()
			return
		case <-time.After(sendDelay):
		}
		s.sendState(s.sender.ctx)
	}
}

// sendLast tells Andon about a change made just before closing, e.g. by a command.
func (s *Service) sendLast() {
	if !s.sender.changed.Load() {
		return
	}
	ctx, cancel := context.WithTimeout(context.Background(), lastSend)
	defer cancel()
	s.sendState(ctx)
}

func (s *Service) sendState(ctx context.Context) {
	if s.andonURL() == "" {
		return
	}
	hook, err := secrets.Get(config.AndonHookKey)
	if err != nil { // reading only; no keyring says no more than that
		s.setSendError("")
		return
	}
	s.sender.changed.Store(false) // before the look: a change from here on counts as new
	state := s.andonState()
	if s.sender.sent != nil && s.sender.hook == hook && reflect.DeepEqual(*s.sender.sent, state) {
		return
	}
	if err = andon.Send(ctx, hook, state); err == nil {
		s.sender.sent, s.sender.hook = &state, hook
	} else {
		s.sender.sent = nil // send again, whatever the state is then
		s.sender.changed.Store(true)
	}

	s.setSendError(s.sendErrorText(err))
}

func (s *Service) setSendError(text string) {
	s.docs.mu.Lock()
	defer s.docs.mu.Unlock()
	s.docs.sendError = text
}

func (s *Service) sendErrorText(err error) string {
	switch {
	case err == nil || errors.Is(err, context.Canceled):
		return ""
	case errors.Is(err, andon.ErrHook):
		return i18n.T(s.lang, "andonBadHook")
	}
	return i18n.T(s.lang, "andonNotSent", err)
}

// andonState counts the batches as the board shows them.
func (s *Service) andonState() andon.State {
	out := andon.State{Conformity: s.checkNotes(false).Conformity}
	s.store.Lock()
	defer s.store.Unlock()
	out.Claimed, _ = s.store.Claims()
	for _, b := range s.store.All() {
		switch b.Column() {
		case batch.ColumnReview:
			out.Review++
		case batch.ColumnFeedback:
			out.Feedback++
		case batch.ColumnDone:
			out.Done++
		}
	}
	return out
}
