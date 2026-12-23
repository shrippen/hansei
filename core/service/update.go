package service

import (
	"errors"
	"os"
	"path/filepath"
	"sync"
	"time"

	"gopkg.in/yaml.v3"

	"git.arianw.de/shrippen/hansei/core/update"
)

const (
	updateFile  = "update.yaml"
	updateEvery = 24 * time.Hour
)

// updateMemory is what update.yaml keeps, so a restart does not ask again.
type updateMemory struct {
	Asked     time.Time      `yaml:"asked"` // also when nothing came back: at most one request a day
	Latest    update.Release `yaml:"latest"`
	Dismissed string         `yaml:"dismissed,omitempty"` // version whose hint you closed
}

// updateCheck guards the memory; reads and writes go through the file.
type updateCheck struct {
	mu     sync.Mutex
	asking bool
}

// newRelease returns the release to point at, nil if there is none or the check is off.
// An old answer is renewed in the background; failures stay silent.
func (s *Service) newRelease() *update.Release {
	s.cfgMu.Lock()
	off := s.cfg.NoUpdateCheck
	s.cfgMu.Unlock()
	if off || !s.updateOffered() {
		return nil // "dev" has no newer version
	}

	s.update.mu.Lock()
	defer s.update.mu.Unlock()
	m := s.readUpdate()
	if age := s.opts.Now().Sub(m.Asked); (age >= updateEvery || age < 0) && !s.update.asking && s.ctx.Err() == nil {
		s.askUpdate(m)
	}
	if !update.Newer(m.Latest.Version, s.opts.Version) || m.Latest.Version == m.Dismissed {
		return nil
	}
	return &m.Latest
}

// updateOffered is false in the demo, in a store build, with HANSEI_UPDATE_CHECK=0 and in a
// build without a version: "dev" has no newer one.
func (s *Service) updateOffered() bool {
	return s.opts.UpdateURL != "" && !s.opts.Demo && update.Numbered(s.opts.Version)
}

// askUpdate asks once in the background. The time is saved first: if that fails, nobody asks,
// or every start would.
func (s *Service) askUpdate(m updateMemory) {
	m.Asked = s.opts.Now()
	if s.writeUpdate(m) != nil {
		return
	}
	s.update.asking = true
	s.wg.Add(1)
	go func() {
		defer s.wg.Done()
		latest, err := update.Latest(s.ctx, s.opts.UpdateURL)

		s.update.mu.Lock()
		s.update.asking = false
		if err == nil {
			m := s.readUpdate() // the hint may have been closed meanwhile
			m.Latest = latest
			err = s.writeUpdate(m)
		}
		s.update.mu.Unlock()
		if err == nil && update.Newer(latest.Version, s.opts.Version) {
			s.publish(Event{Kind: EventVault}) // the front ends load the start page again
		}
	}()
}

// DismissUpdate hides the hint for the version it showed; the next release shows again.
func (s *Service) DismissUpdate(version string) error {
	s.update.mu.Lock()
	defer s.update.mu.Unlock()
	m := s.readUpdate()
	m.Dismissed = version
	return s.writeUpdate(m)
}

func (s *Service) updatePath() string { return filepath.Join(s.opts.DataDir, updateFile) }

// readUpdate returns an empty memory if the file is missing or broken.
func (s *Service) readUpdate() updateMemory {
	var m updateMemory
	raw, err := os.ReadFile(s.updatePath())
	if err != nil || yaml.Unmarshal(raw, &m) != nil {
		return updateMemory{}
	}
	return m
}

func (s *Service) writeUpdate(m updateMemory) error {
	raw, err := yaml.Marshal(m)
	if err != nil {
		return err
	}
	tmp := s.updatePath() + ".tmp"
	if err := os.WriteFile(tmp, raw, 0o600); err != nil {
		return errors.Join(err, os.Remove(tmp))
	}
	return os.Rename(tmp, s.updatePath())
}
