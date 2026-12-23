package service

import "git.arianw.de/shrippen/hansei/core/i18n"

// reason is a quick reason: one key or click instead of a typed sentence.
type reason struct {
	code     string // stored with a message and given to the AI
	reject   bool   // offered when a change is rejected
	feedback bool   // offered with feedback to the AI
}

// reasons is the only list of quick reasons. The label of a code is "reason.<code>" in core/i18n.
var reasons = []reason{
	{code: "wrong-fact", reject: true, feedback: true},
	{code: "unneeded", reject: true},
	{code: "too-long", reject: true, feedback: true},
	{code: "rulebook", reject: true, feedback: true},
	{code: "style", reject: true},
	{code: "later", reject: true},
	{code: "question", feedback: true},
}

// reasonViews gives the front ends the list with its labels, in the order to show.
func reasonViews(lang string) []ReasonView {
	out := make([]ReasonView, 0, len(reasons))
	for _, r := range reasons {
		out = append(out, ReasonView{Code: r.code, Label: i18n.T(lang, "reason."+r.code), Reject: r.reject, Feedback: r.feedback})
	}
	return out
}
