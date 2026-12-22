// Package andon talks to Andon, the homelab dashboard that compares the documentation in the
// vault with the compose files. It answers what is missing or outdated and hears how far
// Hansei is; it never sees a note.
//
//	GET <url>/api/docs   {"complete": true, "findings": [{"id": "docs.missing:regis/kometa", …}]}
//	POST <webhook>       {"state": {"review": 2, …, "claimed": ["docs.missing:regis/kometa"]}}
package andon

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"strings"
	"time"
)

const (
	docsPath   = "/api/docs"
	timeout    = 10 * time.Second
	maxAnswer  = 8 << 20 // bytes; a hundred stacks are some ten KB
	authHeader = "Authorization"
	bearer     = "Bearer "
)

// Rules of the findings, as Andon names them.
const (
	Missing        = "docs.missing"          // a stack without a note
	Orphan         = "docs.orphan"           // a note whose compose link leads nowhere
	DeprecatedLive = "docs.deprecated_live"  // a note marked deprecated, its stack still exists
	Drift          = "docs.drift"            // frontmatter that differs from the compose file
	NotDeployed    = "docs.not_deployed"     // a stack in the repo that does not run
	Unknown        = "docs.deployed_unknown" // a running stack no repo knows
)

// Rules lists the rules in display order.
var Rules = []string{Missing, Orphan, DeprecatedLive, Drift, NotDeployed, Unknown}

var (
	// ErrKey means Andon does not accept the token.
	ErrKey = errors.New("andon: token rejected")
	// ErrHook means Andon does not know the webhook address, e.g. after a new one was made.
	ErrHook = errors.New("andon: webhook address rejected")
)

// Docs is Andon's answer. Complete is false while Andon could not read every stack or note:
// then a finding that is gone is not fixed.
type Docs struct {
	Complete bool      `json:"complete"`
	Findings []Finding `json:"findings"`
}

// Finding is one stack or note to look at.
type Finding struct {
	ID       string    `json:"id"`
	Rule     string    `json:"rule"`
	Host     string    `json:"host"`
	Stack    string    `json:"stack"`
	Note     string    `json:"note"`
	Path     string    `json:"path"` // in the vault, "" without a note
	Link     string    `json:"link"` // the note's compose link
	Compose  string    `json:"compose"`
	Services []Service `json:"services"`
	Changes  []Change  `json:"changes"`
}

// Service is a service of the compose file; Andon leaves out environment and labels.
type Service struct {
	Name  string   `json:"name"`
	Image string   `json:"image"`
	Ports []string `json:"ports"`
}

// Change is a frontmatter field that differs: the note's value and the real one.
type Change struct {
	Field string `json:"field"`
	Old   string `json:"old"`
	New   string `json:"new"`
	From  string `json:"from"` // compose or komodo
}

// client follows no redirect: it would carry the token to another port, a POST would become a
// GET, and a login page would count as success.
var client = &http.Client{CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}

// Fetch reads the findings. The token travels in a header, so no error and no log shows it.
func Fetch(ctx context.Context, base, token string) (Docs, error) {
	ctx, cancel := context.WithTimeout(ctx, timeout)
	defer cancel()
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, strings.TrimRight(base, "/")+docsPath, nil)
	if err != nil {
		return Docs{}, fmt.Errorf("andon: %w", err)
	}
	req.Header.Set(authHeader, bearer+token)

	res, err := client.Do(req)
	if err != nil {
		return Docs{}, fmt.Errorf("andon: %w", bare(err))
	}
	defer res.Body.Close()
	switch res.StatusCode {
	case http.StatusOK:
	case http.StatusUnauthorized, http.StatusForbidden:
		return Docs{}, ErrKey
	default:
		return Docs{}, fmt.Errorf("andon: %s", res.Status)
	}

	var out Docs
	if err := json.NewDecoder(io.LimitReader(res.Body, maxAnswer)).Decode(&out); err != nil {
		return Docs{}, fmt.Errorf("andon: unreadable answer: %w", err)
	}
	return out, nil
}

// bare drops the address from a network error, the caller knows it.
func bare(err error) error {
	var ue *url.Error
	if errors.As(err, &ue) {
		return ue.Err
	}
	return err
}

// State is what Hansei tells Andon; each one replaces the last.
type State struct {
	Review     int      `json:"review"` // batches by column
	Feedback   int      `json:"feedback"`
	Done       int      `json:"done"`
	Conformity float64  `json:"conformity"` // share of notes that follow the rules, 0..1
	Claimed    []string `json:"claimed"`    // IDs of the findings open batches work on
}

// Send posts the state to the webhook of Andon's Hansei connection. The address carries its
// own signature: it is a secret and stands in no error.
func Send(ctx context.Context, hook string, state State) error {
	ctx, cancel := context.WithTimeout(ctx, timeout)
	defer cancel()
	raw, err := json.Marshal(map[string]State{"state": state})
	if err != nil {
		return err
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, hook, bytes.NewReader(raw))
	if err != nil {
		return fmt.Errorf("andon: %w", bare(err))
	}
	req.Header.Set("Content-Type", "application/json")

	res, err := client.Do(req)
	if err != nil {
		return fmt.Errorf("andon: %w", bare(err))
	}
	defer res.Body.Close()
	switch {
	case res.StatusCode == http.StatusNotFound:
		return ErrHook
	case res.StatusCode >= http.StatusMultipleChoices:
		return fmt.Errorf("andon: %s", res.Status)
	}
	return nil
}
