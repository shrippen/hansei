package main

import (
	"errors"
	"os"
	"os/exec"
	"strings"
	"syscall"
	"time"

	"git.arianw.de/shrippen/hansei/core/config"
	"git.arianw.de/shrippen/hansei/core/rpc"
)

const (
	daemonIdle  = "15m" // as the KDE app starts it
	daemonStart = 15 * time.Second
	daemonPoll  = 100 * time.Millisecond
)

// ensureDaemon starts a daemon if none answers and waits for its socket. An open terminal
// interface answers too; the task then runs there.
func ensureDaemon() error {
	if daemonAnswers() {
		return nil
	}
	if _, err := config.Load(""); err != nil {
		return setupHint(err) // the daemon would end at once and nobody would see why
	}
	self, err := os.Executable()
	if err != nil {
		return err
	}
	ended := make(chan error, 1)
	if !startUnit(self) {
		cmd := exec.Command(self, "daemon", "--idle", daemonIdle)
		cmd.SysProcAttr = &syscall.SysProcAttr{Setsid: true}
		if err := cmd.Start(); err != nil {
			return err
		}
		go func() { ended <- cmd.Wait() }()
	}

	for end := time.Now().Add(daemonStart); time.Now().Before(end); time.Sleep(daemonPoll) {
		if daemonAnswers() {
			return nil
		}
		select {
		case <-ended:
			if daemonAnswers() { // another one was faster
				return nil
			}
			return errors.New("the daemon does not start; run \"hansei daemon\" in a terminal to see why")
		default:
		}
	}
	return errors.New("the daemon does not answer")
}

// startUnit starts the daemon as a systemd unit of its own: systemd ends everything in the
// unit of the caller with it, e.g. when KRunner restarts. false: no systemd, or a key in the
// environment, which would end up in the unit's file.
func startUnit(self string) bool {
	args := []string{"--user", "--quiet", "--collect", "--description=Hansei daemon"}
	for _, kv := range os.Environ() {
		name, _, _ := strings.Cut(kv, "=")
		if strings.HasPrefix(name, "HANSEI_KEY_") {
			return false
		}
		if strings.HasPrefix(name, "HANSEI_") {
			args = append(args, "--setenv="+kv)
		}
	}
	args = append(args, "--", self, "daemon", "--idle", daemonIdle)
	return exec.Command("systemd-run", args...).Run() == nil
}

func daemonAnswers() bool {
	cl, err := rpc.Dial(rpc.SocketPath())
	if err != nil {
		return false
	}
	cl.Close()
	return true
}
