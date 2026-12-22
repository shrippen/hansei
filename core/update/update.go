// Package update asks whether a newer release exists. It never downloads or installs one.
//
//	GET versions.json   no parameters, no cookies: nothing tells who asks
//
// Format and rules: shrippen.github.io, overview/VERSIONS.md.
package update

import (
	"cmp"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"strconv"
	"strings"
	"time"
	"unicode"
)

const (
	project  = "hansei"
	format   = 1
	timeout  = 10 * time.Second
	maxBytes = 1 << 20
	https    = "https://"
)

// Release is the latest release and its page.
type Release struct {
	Version string `yaml:"version" json:"version"`
	URL     string `yaml:"url" json:"url"`
}

// Latest reads the latest release; the zero Release if the list has none for Hansei.
func Latest(ctx context.Context, url string) (Release, error) {
	ctx, cancel := context.WithTimeout(ctx, timeout)
	defer cancel()
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, url, nil)
	if err != nil {
		return Release{}, err
	}
	res, err := http.DefaultClient.Do(req)
	if err != nil {
		return Release{}, err
	}
	defer res.Body.Close()
	if res.StatusCode != http.StatusOK {
		return Release{}, fmt.Errorf("update: %s", res.Status)
	}

	var list struct {
		Format   int                `json:"format"`
		Projects map[string]Release `json:"projects"`
	}
	if err := json.NewDecoder(io.LimitReader(res.Body, maxBytes)).Decode(&list); err != nil {
		return Release{}, fmt.Errorf("update: %w", err)
	}
	r := list.Projects[project]
	if list.Format != format || !Numbered(r.Version) || !strings.HasPrefix(r.URL, https) || !printable(r.Version+r.URL) {
		return Release{}, nil
	}
	return r, nil
}

// printable keeps control characters away from the terminal.
func printable(s string) bool {
	return strings.IndexFunc(s, func(r rune) bool { return !unicode.IsPrint(r) }) < 0
}

// Newer reports whether version a is newer than b: parts compare as numbers, missing ones
// count 0, what follows "-" or "+" is ignored. A build without a number, e.g. "dev", has no newer.
func Newer(a, b string) bool {
	if !Numbered(a) || !Numbered(b) {
		return false
	}
	x, y := parts(a), parts(b)
	for i := range max(len(x), len(y)) {
		if d := cmp.Compare(at(x, i), at(y, i)); d != 0 {
			return d > 0
		}
	}
	return false
}

// Numbered reports whether v is a version; "dev" is none.
func Numbered(v string) bool { return len(parts(v)) > 0 }

// parts splits "v0.10.0-rc1" into 0, 10, 0; nil if it is no version.
func parts(v string) []int {
	v = strings.TrimPrefix(v, "v")
	if i := strings.IndexAny(v, "-+"); i >= 0 {
		v = v[:i]
	}
	var out []int
	for _, p := range strings.Split(v, ".") {
		n, err := strconv.Atoi(p)
		if err != nil {
			return nil
		}
		out = append(out, n)
	}
	return out
}

func at(list []int, i int) int {
	if i < len(list) {
		return list[i]
	}
	return 0
}
