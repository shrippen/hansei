package service

import (
	"os"
	"reflect"
	"testing"

	"git.arianw.de/shrippen/hansei/core/config"
)

// fullPatch sets every setting a front end can change to a value that is not the default.
func fullPatch() SettingsPatch {
	return SettingsPatch{
		Allow:       ptr([]string{"IT", "Projekte"}),
		Block:       ptr([]string{"Archiv", "Tagebuch"}),
		LocalOnly:   ptr([]string{"Projekte"}),
		Provider:    ptr("zweiter"),
		Providers:   ptr([]ProviderView{{Name: "zweiter", Kind: "openai", Model: "m", BaseURL: "http://localhost:1/v1", Fallback: "f", Local: true, PriceIn: 1, PriceOut: 2, Currency: "EUR"}}),
		Style:       ptr("kante"),
		Codenames:   ptr(map[string]string{"ALT": "Neu"}),
		Required:    ptr(map[string][]string{"IT": {"Gerät"}}),
		ReviewDays:  ptr(42),
		MonthLimit:  ptr(12.5),
		UpdateCheck: ptr(false),
		Rulebooks:   ptr([]config.Rulebook{{Folder: "IT", Files: []string{"IT/Design.md"}}}),
	}
}

func ptr[T any](v T) *T { return &v }

// Every field of the patch reaches the file and comes back. A new field without a value in
// fullPatch, or one that saving forgets, fails here.
func TestSetSettingsKeepsEveryField(t *testing.T) {
	s, c := open(t)
	before, _ := s.Settings()
	if err := c.Save(); err != nil {
		t.Fatal(err)
	}
	patch := fullPatch()
	if _, err := s.SetSettings(patch); err != nil {
		t.Fatal(err)
	}
	saved, err := config.Load(c.Path())
	if err != nil {
		t.Fatal(err)
	}
	s.cfg = saved // what counts is the file, not the copy in memory
	after, _ := s.Settings()

	want, old, got := reflect.ValueOf(patch), reflect.ValueOf(before), reflect.ValueOf(after)
	for i := range want.NumField() {
		name := want.Type().Field(i).Name
		if want.Field(i).IsNil() {
			t.Errorf("%s: fullPatch has no value", name)
			continue
		}
		v := want.Field(i).Elem().Interface()
		if name == "Providers" {
			continue // compared below: the view adds the state of the key
		}
		if reflect.DeepEqual(old.FieldByName(name).Interface(), v) {
			t.Errorf("%s: fullPatch does not change it", name)
		}
		if !reflect.DeepEqual(got.FieldByName(name).Interface(), v) {
			t.Errorf("%s: %v, want %v", name, got.FieldByName(name).Interface(), v)
		}
	}
	p := after.Providers[0]
	p.HasKey, p.Default = false, false
	if want := (*patch.Providers)[0]; len(after.Providers) != 1 || p != want {
		t.Errorf("Providers: %+v, want %+v", p, want)
	}
}

// What the patch leaves out stays as the file has it, also what no front end can change.
func TestSetSettingsKeepsTheRest(t *testing.T) {
	s, c := open(t)
	c.ImportQueue, c.MaxTurns = "/tmp/queue", 7
	if err := c.Save(); err != nil {
		t.Fatal(err)
	}
	if _, err := s.SetSettings(SettingsPatch{ReviewDays: ptr(42)}); err != nil {
		t.Fatal(err)
	}
	saved, err := config.Load(c.Path())
	if err != nil {
		t.Fatal(err)
	}
	if saved.ImportQueue != "/tmp/queue" || saved.MaxTurns != 7 || saved.Checks.ReviewField != "letzte Prüfung" || !reflect.DeepEqual(saved.Allow, []string{"IT"}) {
		t.Errorf("changed beside the patch: %+v", saved)
	}
}

// A rejected change leaves file and running service alone.
func TestSetSettingsRejectsBadValues(t *testing.T) {
	s, c := open(t)
	if err := c.Save(); err != nil {
		t.Fatal(err)
	}
	for name, p := range map[string]SettingsPatch{
		"style":    {Style: ptr("bunt")},
		"provider": {Provider: ptr("fehlt")},
		"limit":    {MonthLimit: ptr(-1.0)},
		"model":    {Providers: ptr([]ProviderView{{Name: "script", Kind: "script"}})},
	} {
		if _, err := s.SetSettings(p); err == nil {
			t.Errorf("%s: no error", name)
		}
	}
	saved, _ := config.Load(c.Path())
	if saved.Style != config.StyleSystem || s.cfg.Style != config.StyleSystem || s.cfg.Provider != "script" || s.cfg.Providers[0].Model != "script" {
		t.Errorf("changed: %+v", s.cfg)
	}
}

// A settings file that cannot be read is not overwritten with the values in memory.
func TestSetSettingsKeepsBrokenFile(t *testing.T) {
	s, c := open(t)
	const broken = "vault: [kaputt"
	writeFile(t, c.Path(), broken)
	if _, err := s.SetSettings(SettingsPatch{ReviewDays: ptr(42)}); err == nil {
		t.Error("no error for a broken settings file")
	}
	if raw, _ := os.ReadFile(c.Path()); string(raw) != broken {
		t.Errorf("file changed: %s", raw)
	}
}

func writeFile(t *testing.T, path, text string) {
	t.Helper()
	if err := os.WriteFile(path, []byte(text), 0o600); err != nil {
		t.Fatal(err)
	}
}
