package update

import (
	"context"
	"net/http"
	"net/http/httptest"
	"testing"
)

func TestNewer(t *testing.T) {
	for _, c := range []struct {
		a, b string
		want bool
	}{{"0.10.0", "0.9.3", true}, {"0.9.3", "0.10.0", false}, {"1.0", "1.0.0", false}, {"v1.0.1", "1.0", true},
		{"1.1.0-rc1", "1.0.9", true}, {"1.0.0+2", "1.0.0", false}, {"1.0.0", "dev", false}, {"", "0.1.0", false}} {
		if got := Newer(c.a, c.b); got != c.want {
			t.Errorf("%s newer than %s: %v", c.a, c.b, got)
		}
	}
}

func TestLatest(t *testing.T) {
	body := ""
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodGet || r.URL.RawQuery != "" || len(r.Cookies()) > 0 {
			t.Errorf("the request tells more than it has to: %s %s", r.Method, r.URL)
		}
		_, _ = w.Write([]byte(body))
	}))
	defer srv.Close()

	const found = `{"format":1,"projects":{"hansei":{"version":"0.2.0","date":"2027-01-01","url":"https://example/v0.2.0"}}}`
	for _, c := range []struct{ name, body, want string }{
		{"found", found, "0.2.0"},
		{"no entry, before the first release", `{"format":1,"projects":{"andon":{"version":"9","url":"https://x"}}}`, ""},
		{"unknown format", `{"format":2,"projects":{"hansei":{"version":"0.2.0","url":"https://x"}}}`, ""},
		{"no https", `{"format":1,"projects":{"hansei":{"version":"0.2.0","url":"javascript:x"}}}`, ""},
		{"control characters in the version", `{"format":1,"projects":{"hansei":{"version":"0.2.0-\u001b[31mX","url":"https://x"}}}`, ""},
		{"control characters in the address", `{"format":1,"projects":{"hansei":{"version":"0.2.0","url":"https://x/\u001b]0;evil\u0007"}}}`, ""},
		{"no version", `{"format":1,"projects":{"hansei":{"version":"\u001b[31m","url":"https://x"}}}`, ""},
	} {
		body = c.body
		r, err := Latest(context.Background(), srv.URL)
		if err != nil || r.Version != c.want {
			t.Errorf("%s: %+v %v", c.name, r, err)
		}
	}
	body = "<html>"
	if _, err := Latest(context.Background(), srv.URL); err == nil {
		t.Error("a web page is no list")
	}
}
