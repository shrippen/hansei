package service

import (
	"net/http"
	"net/http/httptest"
	"os"
	"sync/atomic"
	"testing"
	"time"

	"git.arianw.de/shrippen/hansei/core/config"
	"git.arianw.de/shrippen/hansei/core/testvault"
)

// releases is a list of releases that counts how often it is read.
type releases struct {
	url   string
	asked atomic.Int32
	body  atomic.Value
}

func listed(version string) string {
	return `{"format":1,"projects":{"hansei":{"version":"` + version + `","url":"https://example/` + version + `"}}}`
}

func fakeReleases(t *testing.T, body string) *releases {
	t.Helper()
	r := &releases{}
	r.body.Store(body)
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		r.asked.Add(1)
		_, _ = w.Write([]byte(r.body.Load().(string)))
	}))
	t.Cleanup(srv.Close)
	r.url = srv.URL
	return r
}

// hinted opens a service as a new start does and returns the version its start page points at.
func hinted(t *testing.T, c *config.Config, opts Options) string {
	t.Helper()
	s, err := Open(c, opts)
	if err != nil {
		t.Fatal(err)
	}
	defer s.Close()
	if _, err := s.Home(); err != nil {
		t.Fatal(err)
	}
	s.wg.Wait() // the request runs in the background
	h, _ := s.Home()
	if h.Update == nil {
		return ""
	}
	return h.Update.Version
}

func TestUpdateHint(t *testing.T) {
	r := fakeReleases(t, listed("0.2.0"))
	now := time.Date(2027, 1, 1, 9, 0, 0, 0, time.UTC)
	c := testvault.New(t)
	opts := Options{DataDir: t.TempDir(), Lang: "de", Version: "0.1.0", UpdateURL: r.url, Now: func() time.Time { return now }}
	step := func(what, want string, asked int32) {
		t.Helper()
		if got := hinted(t, c, opts); got != want || r.asked.Load() != asked {
			t.Errorf("%s: shows %q, asked %d times", what, got, r.asked.Load())
		}
	}

	step("first start", "0.2.0", 1)
	step("same day", "0.2.0", 1)

	s, err := Open(c, opts)
	if err != nil {
		t.Fatal(err)
	}
	if err := s.DismissUpdate("0.2.0"); err != nil {
		t.Fatal(err)
	}
	s.Close()
	step("dismissed", "", 1)

	r.body.Store(listed("0.3.0"))
	now = now.Add(updateEvery)
	step("next day, next release", "0.3.0", 2)

	r.body.Store("<html>")
	now = now.Add(updateEvery)
	step("no answer keeps the last one", "0.3.0", 3)
	step("and is not asked again that day", "0.3.0", 3)

	opts.Version = "0.3.0"
	step("updated", "", 3)
}

// Before the first release the list has no entry: nothing shows.
func TestUpdateSilent(t *testing.T) {
	r := fakeReleases(t, `{"format":1,"projects":{}}`)
	if got := hinted(t, testvault.New(t), Options{DataDir: t.TempDir(), Version: "0.1.0", UpdateURL: r.url}); got != "" || r.asked.Load() != 1 {
		t.Errorf("shows %q, asked %d times", got, r.asked.Load())
	}
}

// The hint you close is the one you saw, also when the next release came in meanwhile.
func TestDismissShown(t *testing.T) {
	r := fakeReleases(t, listed("0.3.0"))
	c, opts := testvault.New(t), Options{DataDir: t.TempDir(), Version: "0.1.0", UpdateURL: r.url}
	hinted(t, c, opts)
	s, err := Open(c, opts)
	if err != nil {
		t.Fatal(err)
	}
	if err := s.DismissUpdate("0.2.0"); err != nil {
		t.Fatal(err)
	}
	s.Close()
	if got := hinted(t, c, opts); got != "0.3.0" {
		t.Errorf("shows %q", got)
	}
}

func TestUpdateOff(t *testing.T) {
	r := fakeReleases(t, listed("0.2.0"))
	off := testvault.New(t)
	off.NoUpdateCheck = true
	for name, o := range map[string]struct {
		c    *config.Config
		opts Options
	}{
		"settings":            {off, Options{Version: "0.1.0", UpdateURL: r.url}},
		"demo":                {testvault.New(t), Options{Version: "0.1.0", UpdateURL: r.url, Demo: true}},
		"no address":          {testvault.New(t), Options{Version: "0.1.0"}},
		"a build of your own": {testvault.New(t), Options{Version: "dev", UpdateURL: r.url}},
	} {
		o.opts.DataDir = t.TempDir()
		if got := hinted(t, o.c, o.opts); got != "" || r.asked.Load() != 0 {
			t.Errorf("%s: shows %q, asked %d times", name, got, r.asked.Load())
		}
		if s, err := Open(o.c, o.opts); err != nil {
			t.Fatal(err)
		} else {
			if v, _ := s.Settings(); v.UpdateOffered != (name == "settings") {
				t.Errorf("%s: switch offered: %v", name, v.UpdateOffered)
			}
			s.Close()
		}
		if _, err := os.Stat(o.opts.DataDir + "/" + updateFile); err == nil {
			t.Errorf("%s: left a file", name)
		}
	}
}
