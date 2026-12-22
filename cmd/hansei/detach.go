package main

import (
	"errors"
	"os"
	"os/exec"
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

// ensureDaemon starts a daemon if none answers and waits for its socket. It outlives this
// command, so a caller like KRunner may go away while the AI works.
func ensureDaemon() error {
	if daemonAnswers() {
		return nil
	}
	if _, err := config.Load(""); err != nil {
		return err // the daemon would end at once and nobody would see why
	}
	self, err := os.Executable()
	if err != nil {
		return err
	}
	cmd := exec.Command(self, "daemon", "--idle", daemonIdle)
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
