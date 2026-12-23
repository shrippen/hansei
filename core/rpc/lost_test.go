package rpc

import (
	"path/filepath"
	"testing"

	"git.arianw.de/shrippen/hansei/core/service"
	"git.arianw.de/shrippen/hansei/core/testvault"
)

// A lost connection is an error, not an empty vault.
func TestLostConnectionIsAnError(t *testing.T) {
	svc, err := service.Open(testvault.New(t), service.Options{DataDir: t.TempDir(), Lang: "de"})
	if err != nil {
		t.Fatal(err)
	}
	defer svc.Close()
	sock := filepath.Join(t.TempDir(), "h.sock")
	srv, err := Listen(svc, sock)
	if err != nil {
		t.Fatal(err)
	}
	go srv.Serve()
	defer srv.Close()
	cl, err := Dial(sock)
	if err != nil {
		t.Fatal(err)
	}
	cl.Close()

	calls := map[string]func() error{
		"status":   func() error { _, err := cl.Status(); return err },
		"home":     func() error { _, err := cl.Home(); return err },
		"findings": func() error { _, err := cl.Findings(false); return err },
		"batches":  func() error { _, err := cl.Batches(); return err },
		"journal":  func() error { _, err := cl.Journal(1); return err },
		"settings": func() error { _, err := cl.Settings(); return err },
		"cancel":   func() error { return cl.Cancel("x") },
	}
	for name, call := range calls {
		if call() == nil {
			t.Errorf("%s: no error", name)
		}
	}
	if r := cl.CheckProvider("claude"); r.OK || r.Message == "" {
		t.Errorf("checkProvider: %+v", r)
	}
}
