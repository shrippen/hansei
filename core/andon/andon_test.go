package andon

import (
	"context"
	"errors"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

const token = "lese-token"

// The answer as andon/internal/web/routes_api.go writes it.
const answer = `{"complete":true,"findings":[
 {"id":"docs.missing:regis/kometa","rule":"docs.missing","host":"regis","stack":"kometa","compose":"https://git.example/kometa/compose.yaml","services":[{"name":"kometa","image":"kometateam/kometa:latest","ports":["80:80"]}]},
 {"id":"docs.drift:IT/A.md","rule":"docs.drift","note":"A","path":"IT/A.md","changes":[{"field":"Image","old":"a:1","new":"a:2","from":"compose"}]}]}`

func TestFetch(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.String() != "/api/docs" || r.Header.Get("Authorization") != "Bearer "+token {
			http.Error(w, "unauthorized", http.StatusUnauthorized)
			return
		}
		_, _ = w.Write([]byte(answer))
	}))
	defer srv.Close()

	docs, err := Fetch(context.Background(), srv.URL+"/", token)
	if err != nil {
		t.Fatal(err)
	}
	if !docs.Complete || len(docs.Findings) != 2 || docs.Findings[0].Services[0].Ports[0] != "80:80" || docs.Findings[1].Changes[0].New != "a:2" {
		t.Errorf("%+v", docs)
	}
	if _, err := Fetch(context.Background(), srv.URL, "falsch"); !errors.Is(err, ErrKey) {
		t.Errorf("wrong token: %v", err)
	}
}

// Whatever goes wrong, the error does not hold the token.
func TestFetchErrors(t *testing.T) {
	down := httptest.NewServer(nil)
	down.Close()
	broken := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) { _, _ = w.Write([]byte("<html>")) }))
	defer broken.Close()
	busy := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) { w.WriteHeader(http.StatusBadGateway) }))
	defer busy.Close()

	for name, url := range map[string]string{"down": down.URL, "broken": broken.URL, "busy": busy.URL, "address": "http://bad host"} {
		_, err := Fetch(context.Background(), url, token)
		if err == nil || strings.Contains(err.Error(), token) {
			t.Errorf("%s: %v", name, err)
		}
	}
}

// A login page in front of Andon answers with a redirect: the state did not arrive.
func TestSendRedirect(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/login" {
			http.Redirect(w, r, "/login", http.StatusFound)
		}
	}))
	defer srv.Close()
	if err := Send(context.Background(), srv.URL+"/hooks/7/x", State{}); err == nil {
		t.Error("a redirect counts as sent")
	}
}

// A redirect, e.g. to a login on another port, must not carry the token along.
func TestFetchRedirect(t *testing.T) {
	seen := ""
	login := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		seen = r.Header.Get("Authorization")
		_, _ = w.Write([]byte("{}"))
	}))
	defer login.Close()
	srv := httptest.NewServer(http.RedirectHandler(login.URL, http.StatusFound))
	defer srv.Close()
	if _, err := Fetch(context.Background(), srv.URL, "geheim"); err == nil || seen != "" {
		t.Errorf("error %v, the other server saw %q", err, seen)
	}
}
