# Architecture

How this repository is meant to be built. Where the code differs today is listed under
"Known deviations". Change this file in the PR that changes the structure.

## What it does

Hansei lets an AI propose changes to the notes of an Obsidian vault and lets the user
review them change by change: accept, reject with a reason, edit, give feedback. It
also checks notes against rules that need no AI. One daemon does the work; a KDE app,
a terminal interface and scripts are its front ends.

## Building blocks

| Path | Its one task |
|---|---|
| `core/service/` | The one door for every front end (`API`): tasks and AI runs, review decisions, findings, start page, settings. |
| `core/rpc/` | The same `API` over the daemon's Unix socket (JSON-RPC 2.0): server, client, the list of methods. |
| `core/vault/` | The vault: which folders are allowed or blocked, the index, every read and write of a note. |
| `core/journal/` | The record of every write to the vault, for undo. |
| `core/batch/` | Proposals grouped by topic: files, versions, decisions per change, the thread with the AI; their store on disk. |
| `core/diff/` | Comparing two texts into changes and rows a front end can draw. |
| `core/agent/`, `core/llm/` | Turning a task or feedback into proposals; the providers (Claude, OpenAI-compatible, a scripted one without a model for tests). The agent reads the vault, never writes. |
| `core/rules/`, `core/redact/` | The checks without AI and the rulebook notes; finding and masking secrets before text leaves the machine. |
| `core/andon/` | Reading what Andon, the homelab dashboard, finds when it compares the notes with the compose files, and telling it how far the review is. |
| `core/update/` | Asking the public list of releases whether a newer Hansei exists. |
| `core/config/`, `core/secrets/`, `core/stats/`, `core/i18n/` | Settings file; API keys in the keyring; the daily history; the few texts the core itself produces. |
| `core/testvault/` | Small vaults for tests. |
| `tui/` | The terminal interface: screens, keys, drawing. `tui/kante/` is a synced copy of the palette. |
| `kde/src/`, `kde/qml/`, `kde/po/` | The KDE app: its start (C++), the pages and their components, its translations. The client of the socket is `crates/kde/`. `kde/qml/Kante/` is a synced copy of the design system, never edited here. |
| `cmd/hansei/`, `internal/cli/` | The program `hansei`: daemon, terminal interface and the commands for scripts; the hook for extra commands. |
| `internal/demo/`, `demo/`, `kde/demo/` | The demo world with a scripted AI, only in a demo build; its start and screenshots. |
| `contrib/`, `kde/dolphin/`, `kde/krunner/`, `scripts/`, `docs/`, `tools/` | systemd units; the Dolphin action; the KRunner plugin, which only starts the command `hansei auftrag`; release gate and Kante sync; landing page; the structure check (synced copy). |

### The Rust port

The Go code above moves to Rust (issue #56). Until the last step Go is what runs and ships.
Each crate in `crates/` takes the task of the Go package of the same name; the compiler keeps
the layers, as a crate reaches only what its `Cargo.toml` lists. New is `crates/files/`: it
replaces a file in one step, for every crate that stores something. `crates/wire/` holds the
messages on the socket; `crates/kde/`, the client of the KDE app, takes only them and the settings
from the core. It runs and ships already.
`crates/hansei/` is the program (`cmd/hansei`), `crates/tui/` the terminal interface.
Only `crates/llm` uses an async runtime, so that a run can be stopped while it waits; everything
else works with threads.

## Layers

```
 kde/ (QML, crates/kde)      tui/           cmd/hansei (commands for scripts)
        │ socket               │ in process or socket        │
        ▼                      ▼                             ▼
 core/rpc  ─────────────►  core/service  (API: the one door)
                               │
      ┌────────────┬───────────┼─────────────┬──────────────┐
      ▼            ▼           ▼             ▼              ▼
 core/agent    core/batch   core/rules   core/journal   config, secrets,
      │        (uses diff)  (uses redact)               stats, i18n
      ▼            │           │
 core/llm          └─────┬─────┘
      │                  ▼
      ▼             core/vault ─► the notes on disk
 the AI provider
 (agent reads core/vault too, through its tools)

 core/service ─► core/andon ─► Andon in the home network
 core/service ─► core/update ─► the public list of releases
```

- A front end knows the core through `service.API` only, in process or over the
  socket. The types of `core/batch` and `core/diff` are the words both sides share;
  a front end calls none of their functions that read or write.
- `cmd/hansei` starts the program: it loads the settings, builds the service and
  opens or dials the socket. `hansei init` writes the first settings file itself,
  because no service exists before it.
- A front end displays and takes input. Every decision about the review (which
  change comes next, which file opens, what is folded, which reasons exist) is made
  in the core and comes with the answer; the two front ends do not each rebuild it.
- Every read and write of the vault goes through `core/vault`, which keeps blocked
  folders out. The service records every write in the journal, with the text before
  and after.
- The agent proposes and never writes; only an accepted change reaches the vault,
  through the service.
- Text is redacted before it leaves the machine; only `core/llm` talks to a provider.
- Only `core/andon` talks to Andon. It does not know the vault: the service drops what
  concerns blocked folders and sends only counts and the IDs of Andon's own findings.
- Only `core/update` asks for releases: one plain GET a day that tells nothing about the user.
- `API`, the method list of `core/rpc` and the client stay equal: a new call is added
  to all three.
- An error while saving is reported to the front end and never dropped.
- A setting is carried over at one place when it is saved.
- One file per screen in a front end; a file's name says its topic.
- Demo code is in the build only with the tag `demo`; the release gate checks it.

## Where new things go

| Change | Touch |
|---|---|
| A new call for the front ends | `core/service/api.go` and its implementation, `core/rpc/methods.go` and `client.go`; then the QML store, and `tui/` |
| A rule of the review (order, folding, reasons) | `core/service/` or `core/batch/`, with a test; the front ends only show it |
| A new check without AI | `core/rules/`, with a test |
| A new finding from Andon | `core/andon/` (its name), its title and task in `core/i18n/` |
| A new AI provider | `core/llm/` |
| A new tool the AI may use | `core/agent/tools.go`; it reads through `core/vault` |
| A new setting | `core/config/`, `core/service/settings.go` and `views.go`, the settings page in `kde/qml/` and `tui/settings.go` |
| A text | In the KDE app with `i18n`, then `kde/po/`; in the terminal interface `tui/text.go`; a text the core produces in `core/i18n/` |
| A new screen | A page in `kde/qml/` and a file in `tui/` with its keys and its view |
| A new command for scripts | `cmd/hansei/` |
| A design element that is missing | Kante, then `scripts/sync-kante.sh`; never the copies here |

## Known deviations

- `hansei import` takes a text from `core/i18n` itself instead of from the service
  (not in `AUDIT.md`).
