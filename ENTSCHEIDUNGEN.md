# Entscheidungen

Konzept und Entwürfe: Artifact „Hansei“ (Konzeptstudie, 27.09.2026). Plan und Stand: Issues auf Gitea.

| Frage | Entscheidung |
|---|---|
| Form | Eigenständig, kein Obsidian-Plugin, keine Erweiterung von andon (andon bleibt lesend) |
| Technik | Kern und TUI in Rust (seit 01.01.2027, vorher Go), KDE-App Rust/QML (Qt6, Kirigami) als Client über JSON-RPC |
| Oberfläche | Review-Strecke als Kern, Werkbank als zweite Sicht auf dieselben Batches |
| Feedback | Immer möglich: pro Hunk, Datei, Batch; Versionen pro Datei; wiederholtes Feedback → Regel-Vorschlag |
| Diff | Standard nebeneinander, beide Seiten gekoppelt, Füllzeilen gegenüber Löschungen |
| Stile | System (Standard), Kante Light, Kante – opt-in wie in der Kante-README |
| KI | Offen: Claude (SDK), OpenAI-kompatibel (Ollama, LM Studio); manuell, Automatisierung optional |
| Kontext | Index + gezieltes Lesen über Werkzeuge statt Vault-Dump |
| Reichweite | Freigabe pro Ordner, Sperrliste schlägt alles, „nur lokal“ pro Ordner; Regelwerk pro Ordner |
| Schreiben | In den lokalen Tresor (Fast Note Sync verteilt), eigenes Journal zum Rückgängigmachen |
| Doku-Abgleich (01.10.2026) | andon erkennt Lücken Doku ↔ Compose (kennt Komodo, Gitea, Docker); Hansei erkennt nicht doppelt, sondern holt die Befunde und macht Batches daraus |
| Mehrbenutzer | Nicht geplant, solange der Tresor persönlich ist |

## Releases

Der Update-Hinweis liest `shrippen.github.io/versions.json` (Format und Regeln:
`shrippen.github.io/overview/VERSIONS.md`). Nach jedem Release dort
`python3 overview/tools/build-versions.py` laufen lassen und `docs/versions.json` committen.
Ein Flathub-Build bekommt keinen Hinweis, dort meldet der Store die Updates.
