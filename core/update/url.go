//go:build !noupdate

package update

// URL is the list of releases. Builds that a store updates (Flathub) leave the check out:
// go build -tags noupdate.
const URL = "https://shrippen.github.io/versions.json"
