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
| `crates/service/` | The one door for every front end (`Api`): tasks and AI runs, review decisions, findings, start page, settings. |
| `crates/rpc/`, `crates/wire/` | The same `Api` over the daemon's Unix socket (JSON-RPC 2.0): server, client, the list of methods; the messages and where the socket is. |
| `crates/vault/` | The vault: which folders are allowed or blocked, the index, every read and write of a note. |
| `crates/journal/` | The record of every write to the vault, for undo. |
| `crates/batch/` | Proposals grouped by topic: files, versions, decisions per change, the thread with the AI; their store on disk. |
| `crates/diff/` | Comparing two texts into changes and rows a front end can draw. |
| `crates/agent/`, `crates/llm/` | Turning a task or feedback into proposals; the providers (Claude, OpenAI-compatible, a scripted one without a model for tests). The agent reads the vault, never writes. |
| `crates/rules/`, `crates/redact/` | The checks without AI and the rulebook notes; finding and masking secrets before text leaves the machine. |
| `crates/andon/` | Reading what Andon, the homelab dashboard, finds when it compares the notes with the compose files, and telling it how far the review is. |
| `crates/update/` | Asking the public list of releases whether a newer Hansei exists. |
| `crates/config/`, `crates/secrets/`, `crates/stats/`, `crates/i18n/` | Settings file; API keys in the keyring; the daily history; the few texts the core itself produces. |
| `crates/files/`, `crates/testvault/` | Replacing a file in one step, for every crate that stores something; small vaults for tests. |
| `crates/tui/` | The terminal interface: screens, keys, drawing. `crates/tui/kante/` is a synced copy of the palette. |
| `crates/kde/`, `kde/` | The KDE app: the client of the socket, which takes only `crates/wire` and `crates/config` from the core; its start (`kde/src/`, C++), the pages and their components, its translations. `kde/qml/Kante/` is a synced copy of the design system, never edited here. |
| `crates/hansei/` | The program `hansei`: daemon, terminal interface and the commands for scripts. |
| `crates/demo/`, `demo/`, `kde/demo/` | The demo world with a scripted AI, only in a demo build; its start and screenshots. |
| `contrib/`, `kde/dolphin/`, `kde/krunner/`, `scripts/`, `docs/`, `tools/` | systemd units; the Dolphin action; the KRunner plugin, which only starts the command `hansei auftrag`; release gate and Kante sync; landing page; the structure check (synced copy). |

Each block in `crates/` is a crate; the compiler keeps the layers, as a crate reaches only what
its `Cargo.toml` lists. Only `crates/llm` uses an async runtime, so that a run can be stopped
while it waits; everything else works with threads.

## Layers

```
 kde/ (QML, crates/kde)      tui            hansei (commands for scripts)
        │ socket               │ in process or socket        │
        ▼                      ▼                             ▼
 rpc (uses wire)  ───────►  service  (Api: the one door)
                               │
      ┌────────────┬───────────┼─────────────┬──────────────┐
      ▼            ▼           ▼             ▼              ▼
    agent        batch       rules        journal      config, secrets,
      │        (uses diff)  (uses redact)               stats, i18n
      ▼            │           │
     llm           └─────┬─────┘
      │                  ▼
      ▼                vault ─► the notes on disk
 the AI provider
 (agent reads the vault too, through its tools)

 service ─► andon ─► Andon in the home network
 service ─► update ─► the public list of releases
```

- A front end knows the core through `Api` only, in process or over the
  socket. The types of `crates/batch` and `crates/diff` are the words both sides share;
  a front end calls none of their functions that read or write.
- `crates/hansei` starts the program: it loads the settings, builds the service and
  opens or dials the socket. `hansei init` writes the first settings file itself,
  because no service exists before it.
- A front end displays and takes input. Every decision about the review (which
  change comes next, which file opens, what is folded, which reasons exist) is made
  in the core and comes with the answer; the two front ends do not each rebuild it.
- Every read and write of the vault goes through `crates/vault`, which keeps blocked
  folders out. The service records every write in the journal, with the text before
  and after.
- The agent proposes and never writes; only an accepted change reaches the vault,
  through the service.
- Text is redacted before it leaves the machine; only `crates/llm` talks to a provider.
- Only `crates/andon` talks to Andon. It does not know the vault: the service drops what
  concerns blocked folders and sends only counts and the IDs of Andon's own findings.
- Only `crates/update` asks for releases: one plain GET a day that tells nothing about the user.
- `Api`, the method list of `crates/rpc` and the client stay equal: a new call is added
  to all three.
- An error while saving is reported to the front end and never dropped.
- A setting is carried over at one place when it is saved.
- One file per screen in a front end; a file's name says its topic.
- Demo code is in the build only with the feature `demo`; the release gate checks it.

## Where new things go

| Change | Touch |
|---|---|
| A new call for the front ends | `crates/service/src/api.rs` and its implementation, `crates/rpc/src/methods.rs` and `client.rs`; then the QML store, and `crates/tui/` |
| A rule of the review (order, folding, reasons) | `crates/service/` or `crates/batch/`, with a test; the front ends only show it |
| A new check without AI | `crates/rules/`, with a test |
| A new finding from Andon | `crates/andon/` (its name), its title and task in `crates/i18n/` |
| A new AI provider | `crates/llm/` |
| A new tool the AI may use | `crates/agent/src/specs.rs` and `tools.rs`; it reads through `crates/vault` |
| A new setting | `crates/config/`, `crates/service/src/settings.rs` and `views.rs`, the settings page in `kde/qml/` and `crates/tui/src/settings.rs` |
| A text | In the KDE app with `i18n`, then `kde/po/`; in the terminal interface `crates/tui/src/texts.rs`; a text the core produces in `crates/i18n/` |
| A new screen | A page in `kde/qml/` and a file in `crates/tui/` with its keys and its view |
| A new command for scripts | `crates/hansei/` |
| A design element that is missing | Kante, then `scripts/sync-kante.sh`; never the copies here |

## Known deviations

- `hansei import` takes a text from `crates/i18n` itself instead of from the service
  (not in `AUDIT.md`).
