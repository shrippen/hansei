package main

import (
	"os"
	"path/filepath"
	"testing"
	"time"

	"git.arianw.de/shrippen/hansei/core/config"
	"git.arianw.de/shrippen/hansei/core/rpc"
	"git.arianw.de/shrippen/hansei/core/testvault"
)

const childLife = 10 * time.Second

// TestMain lets the test binary be the daemon: ensureDaemon starts the program it runs in.
func TestMain(m *testing.M) {
	if len(os.Args) > 1 && os.Args[1] == "daemon" {
		time.AfterFunc(childLife, func() { os.Exit(0) }) // nobody stops it after the test
		main()
		return
	}
	os.Exit(m.Run())
}

// A detached task starts the daemon once; the task is in its list when the command has ended.
func TestDetachedTask(t *testing.T) {
	dir := t.TempDir()
	t.Setenv("HANSEI_SOCKET", filepath.Join(dir, "s"))
	t.Setenv("HANSEI_DATA", dir)
	t.Setenv("HANSEI_CONFIG", filepath.Join(dir, "none.yaml"))
	if err := cmdTask([]string{"--detach", "--", "Alte Namen ersetzen"}); err == nil {
		t.Fatal("started without a config")
	}

	path := filepath.Join(dir, "config.yaml")
	c := config.New(path, testvault.New(t).Vault)
	c.Allow = []string{"IT"}
	c.Providers = []config.Provider{{Name: "closed", Kind: config.KindOpenAI, Model: "m", BaseURL: "http://127.0.0.1:1", Local: true}}
	c.Provider = "closed"
	t.Setenv("HANSEI_CONFIG", path)
	if err := c.Save(); err != nil {
		t.Fatal(err)
	}
	if err := cmdTask([]string{"--detach", "--", "--alte Namen ersetzen"}); err != nil {
		t.Fatal(err)
	}
	if err := ensureDaemon(); err != nil { // answers already: no second one
		t.Fatal(err)
	}

	cl, err := rpc.Dial(rpc.SocketPath())
	if err != nil {
		t.Fatal(err)
	}
	defer cl.Close()
	list, err := cl.Batches()
	if err != nil {
		t.Fatal(err)
	}
	if len(list) != 1 || list[0].Title != "--alte Namen ersetzen" {
		t.Errorf("batches %+v", list)
	}
}
