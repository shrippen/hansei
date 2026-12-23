package main

import (
	"os"
	"path/filepath"
	"strings"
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
	t.Setenv("PATH", dir) // no systemd-run: the test leaves the user's systemd alone
	t.Setenv("HANSEI_SOCKET", filepath.Join(dir, "s"))
	t.Setenv("HANSEI_DATA", dir)
	t.Setenv("HANSEI_CONFIG", filepath.Join(dir, "none.yaml"))
	if err := cmdTask([]string{"--detach", "--", "Alte Namen ersetzen"}); err == nil || !strings.Contains(err.Error(), "hansei init") {
		t.Fatalf("without a config: %v", err)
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

// fakeSystemd stands for systemd-run: a scope keeps the environment and folder of the caller,
// a service gets neither.
const fakeSystemd = `#!/bin/sh
echo "$@" >> "$0.args"
case "$*" in *--scope*) ;; *) cd / && exec /usr/bin/env -i /bin/sh -c 'exit 0' ;; esac
while [ "$1" != "--" ]; do shift; done
shift
exec "$@"
`

// Under systemd the daemon gets a unit of its own, or it ends with the unit of the caller. It
// still sees what the caller sees, here a config in the current folder and a key.
func TestDaemonUnit(t *testing.T) {
	dir := t.TempDir()
	run := filepath.Join(dir, "systemd-run")
	if err := os.WriteFile(run, []byte(fakeSystemd), 0o700); err != nil {
		t.Fatal(err)
	}
	t.Chdir(dir)
	t.Setenv("PATH", dir)
	t.Setenv("HANSEI_SOCKET", filepath.Join(dir, "s"))
	t.Setenv("HANSEI_DATA", dir)
	t.Setenv("HANSEI_CONFIG", "config.yaml")
	t.Setenv("HANSEI_KEY_CLAUDE", "geheim")
	if err := config.New("config.yaml", testvault.New(t).Vault).Save(); err != nil {
		t.Fatal(err)
	}
	if err := ensureDaemon(); err != nil {
		t.Fatal(err)
	}

	raw, err := os.ReadFile(run + ".args")
	if err != nil {
		t.Fatal("no unit of its own")
	}
	if !strings.Contains(string(raw), "--scope") {
		t.Errorf("not a scope: %s", raw)
	}
	if strings.Contains(string(raw), "geheim") {
		t.Errorf("a key on the command line: %s", raw)
	}
}

// Without a systemd that answers, the daemon starts all the same.
func TestDaemonNoSystemd(t *testing.T) {
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, "systemd-run"), []byte("#!/bin/sh\nexit 1\n"), 0o700); err != nil {
		t.Fatal(err)
	}
	t.Setenv("PATH", dir)
	t.Setenv("HANSEI_SOCKET", filepath.Join(dir, "s"))
	t.Setenv("HANSEI_DATA", dir)
	t.Setenv("HANSEI_CONFIG", filepath.Join(dir, "config.yaml"))
	if err := config.New(filepath.Join(dir, "config.yaml"), testvault.New(t).Vault).Save(); err != nil {
		t.Fatal(err)
	}
	if err := ensureDaemon(); err != nil {
		t.Fatal(err)
	}
}
