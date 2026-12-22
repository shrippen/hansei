package service

import (
	"strings"
	"testing"
)

// Every quick reason has a label in both languages and a place where it is offered.
func TestReasons(t *testing.T) {
	for _, lang := range []string{"de", "en"} {
		for _, r := range reasonViews(lang) {
			if strings.HasPrefix(r.Label, "reason.") || r.Label == "" {
				t.Errorf("%s: no %s label", r.Code, lang)
			}
			if !r.Reject && !r.Feedback {
				t.Errorf("%s is offered nowhere", r.Code)
			}
		}
	}
	s, _ := open(t)
	if st, _ := s.Status(); len(st.Reasons) != len(reasons) {
		t.Errorf("status has %d reasons, want %d", len(st.Reasons), len(reasons))
	}
}
