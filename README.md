# Hansei

反省, reflection. An AI proposes edits to your Obsidian notes in batches by topic; you review every
change as a diff, give feedback, and only what you accept is written. Every write can be undone.

Built for the homelab/IT documentation in an Obsidian vault, usable for any folder you allow.

- **Review line:** batches on the left, the diff side by side (old and new scroll as one, deletions
  face a hatched filler), the conversation with the AI on the right. Accept, reject, edit or give
  feedback per change, per file or per batch. Keyboard first.
- **Workbench:** the same batches as a board, from rule findings to “done”.
- **Feedback loop:** every round is a version; repeated feedback becomes a rulebook suggestion.
- **Checks without AI:** plain-text secrets, old code names, required frontmatter, old review
  dates, dead wikilinks, compose copies. Code names with a known replacement are fixed without AI.
- **Scope:** only allowed folders are read; blocked folders are never read, not even for the index;
  local-only folders never reach external providers. Secrets are replaced by placeholders before
  anything leaves the machine, and masked in the diff.
- **Providers:** Claude (official SDK, server-side refusal fallback) and any OpenAI-compatible
  endpoint (Ollama, LM Studio). Keys live in KWallet (Secret Service) or `HANSEI_KEY_<NAME>`.
- **Three front ends, one core:** KDE app (Kirigami), terminal UI, scripts. System style is the
  default; Kante and Kante Light are opt-in.

```
hansei-kde (Rust/QML)─┐                    ┌─ vault (scope, index, writes) ─ journal (undo)
hansei (TUI) ─────────┼─ service ──────────┼─ batches (versions, decisions, thread)
scripts, andon ───────┘   JSON-RPC 2.0     ├─ rules (checks, rulebooks)
                          Unix socket       └─ agent ─ llm (Claude, OpenAI-compatible)
```

## Install

```sh
make build && install -m755 bin/hansei ~/.local/bin/     # Rust 1.95+
make kde && sudo cmake --install kde/build                 # Qt 6.6+, KF 6.8+, ECM, Ninja,
                                                           # Kirigami (+ Addons), syntax-highlighting
hansei init --vault ~/Obsidian/Vault --allow IT --block "Diary,Letters"
```

The KDE app starts the daemon (`hansei daemon`) when needed and offers the same first-run setup.
Keys: `hansei key set claude` (stdin) or in the settings.

From the checkout without installing: `./hansei.sh` builds and starts the app (`tui`, `key`, `build`).

## Use

| | |
|---|---|
| `hansei-kde` | the app; `hansei-kde FOLDER` opens a task for that folder (Dolphin: *Review with Hansei…*) |
| `hansei: TEXT` in KRunner | starts a task; the plugin is built when the KF6 `krunner` package is installed |
| `hansei auftrag --detach TEXT` | the same from a shell: the running daemon (or open terminal interface) does the work, else one is started. In a systemd unit use `--wait` |
| `hansei` | terminal UI, same keys as the app (`?` for help) |
| `hansei befunde [--json]` | rule findings, and those of andon |
| `hansei befunde --batch RULE` | make a batch from the findings of a rule, e.g. `docs.drift` |
| `hansei auftrag [--in IT/Netzwerk] [--wait] TEXT` | start a task, e.g. from `contrib/hansei-befunde.timer` |
| `hansei batches [--json]` | list batches |
| `hansei import` | read the old `review-queue/` (`import_queue` in the config) |

Keys in the review line: `A` accept · `R` reject (with reason) · `E` edit · `F` feedback ·
`J/K` next/previous change · `Shift+J/K` file · `Shift+A/X` whole file · `V` version ·
`Shift+V` history · `M` layout · `U` undo · `Shift+R` propose again · `N` new task · `W` workbench.

andon: Hansei reads what [andon](https://git.arianw.de/shrippen/andon) finds when it compares the notes with the
compose files (service without a note, dead compose link, …) and turns it into batches:

```yaml
andon:
  url: https://andon.example         # final address, redirects are not followed; ~/.config/hansei/config.yaml, then restart the daemon
  template: IT/Vorlagen/Dienst.md    # optional: the pattern for new service notes
```

`hansei key set andon` stores a read token of andon in the keyring. The pages ask at most
every ten minutes; *Check again*, making a batch and `hansei befunde` ask at once. Notes in blocked folders stay out
even if andon names them.

For a service without a note, the batch proposes a new one: filled in from the compose file, after the template or,
without one, after an existing service note. What the compose file does not say (pitfalls, backup, restore) comes as a
question.

`hansei key set andon-webhook` stores the webhook address of andon's Hansei connection (it holds a secret, so it is
not in the config). Hansei then sends how many batches wait and are done, the share of notes that follow the rules,
and the findings it is working on; no note and no title.

AI costs: with a price per provider in the settings, the start page shows the sum of the month. `month_limit`
(settings, *AI providers*) caps it: from there on Hansei refuses paid runs and stops a running one. Without a
price nothing is counted; currencies are not converted, the limit holds for each.

Config: `~/.config/hansei/config.yaml` (`HANSEI_CONFIG`), data: `~/.local/share/hansei` (`HANSEI_DATA`),
socket: `$XDG_RUNTIME_DIR/hansei.sock` (`HANSEI_SOCKET`).

## Develop

```sh
make check          # structure limits, then format, lint and tests
make release        # scripts/check-release.sh: builds what ships, fails on demo leftovers
scripts/sync-kante.sh   # vendors the Kante QML module and palette
kde/Messages.sh     # extracts strings; German in kde/po/de/hansei.po
```

The demo (internal, for screenshots, never shipped) uses the Studio Weber IT docs from the shared
demo world: `demo/start.sh [de|en] [app|tui]`. It exists only with the cargo feature `demo` and
`-DHANSEI_DEMO=ON`; `demo/shots.json` drives `shrippen.github.io/demo/tools/screenshots.py`.

## Update check

Hansei reads `https://shrippen.github.io/versions.json` at most once a day, without parameters or
cookies, and points at a newer release on the start page. It never downloads or installs one.
Turn it off in the settings (`no_update_check: true`) or with `HANSEI_UPDATE_CHECK=0`, set for the daemon
if one runs. The demo and builds without a version never ask; `make build VERSION=0.2.0` sets one. A build that a store updates leaves the check out: `HANSEI_VERSION=0.2.0 cargo build --release --locked -p hansei --features hansei-update/noupdate`.

Architecture: [ARCHITECTURE.md](ARCHITECTURE.md). Working rules: [agent.md](agent.md). Plan: [issues](https://git.arianw.de/shrippen/hansei/issues). Decisions: [ENTSCHEIDUNGEN.md](ENTSCHEIDUNGEN.md).
