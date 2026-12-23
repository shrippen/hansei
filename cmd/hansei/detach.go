package main

import (
	"errors"
	"os"
	"os/exec"
	"slices"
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
	args := []string{self, "daemon", "--idle", daemonIdle}
	if err := startDaemon(append(slices.Clone(ownUnit), args...)); err == nil {
		return nil
	}
	return startDaemon(args) // no systemd
}

// ownUnit runs a command in a systemd unit of its own: systemd ends everything in the unit of
// the caller with it, e.g. when KRunner restarts. A scope keeps the caller's environment.
var ownUnit = []string{"systemd-run", "--user", "--scope", "--quiet", "--collect", "--"}

// startDaemon starts the command and waits until the socket answers or the command has ended.
func startDaemon(args []string) error {
	cmd := exec.Command(args[0], args[1:]...)
	cmd.SysProcAttr = &syscall.SysProcAttr{Setsid: true}
	if err := cmd.Start(); err != nil {
		return err
	}
	ended := make(chan error, 1)
	go func() { ended <- cmd.Wait() }()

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

func daemonAnswers() bool {
	cl, err := rpc.Dial(rpc.SocketPath())
	if err != nil {
		return false
	}
	cl.Close()
	return true
}
