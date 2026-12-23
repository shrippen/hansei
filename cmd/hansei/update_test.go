package main

import (
	"testing"

	"git.arianw.de/shrippen/hansei/core/update"
)

func TestUpdateSwitch(t *testing.T) {
	t.Setenv(updateEnv, "")
	if options().UpdateURL != update.URL {
		t.Error("off without a reason")
	}
	t.Setenv(updateEnv, "0")
	if options().UpdateURL != "" {
		t.Error("HANSEI_UPDATE_CHECK=0 is ignored")
	}
}
