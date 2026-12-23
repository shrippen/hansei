// Package i18n holds the few texts the core itself produces (thread notes, toasts, errors
// shown to people). UIs translate their own strings.
package i18n

import (
	"fmt"
	"os"
	"strings"
)

// Lang returns "de" or "en" from the config value or the environment (LC_ALL, LC_MESSAGES, LANG).
func Lang(configured string) string {
	for _, v := range []string{configured, os.Getenv("LC_ALL"), os.Getenv("LC_MESSAGES"), os.Getenv("LANG"), os.Getenv("LANGUAGE")} {
		v = strings.ToLower(v)
		if strings.HasPrefix(v, "de") {
			return "de"
		}
		if strings.HasPrefix(v, "en") {
			return "en"
		}
	}
	return "en"
}

var catalog = map[string][2]string{ // key → {de, en}
	"written":          {"%s in den Tresor geschrieben", "%s written to the vault"},
	"skipped":          {"%s: alles abgelehnt, nichts geschrieben", "%s: everything rejected, nothing written"},
	"undone":           {"%s zurückgesetzt", "%s reverted"},
	"batchDone":        {"Batch abgeschlossen: %s", "Batch finished: %s"},
	"stale":            {"%s wurde seit dem Vorschlag geändert und die Änderung passt nicht mehr. Neu vorschlagen lassen.", "%s changed since the proposal and the change no longer fits. Ask for a new proposal."},
	"barred":           {"Aus diesem Batch geht nichts mehr an einen externen Anbieter: %s ist gesperrt, nur für lokale Modelle frei oder nicht da. Dafür einen neuen Auftrag starten.", "Nothing of this batch goes to an external provider any more: %s is blocked, for local models only or not there. Start a new task for it."},
	"barredUnknown":    {"Aus diesem Batch geht nichts mehr an einen externen Anbieter: Welche Notizen die KI dafür gelesen hat, ist nicht bekannt. Dafür einen neuen Auftrag starten.", "Nothing of this batch goes to an external provider any more: which notes the AI read for it is unknown. Start a new task for it."},
	"staleClosed":      {"%s wurde seit dem Vorschlag geändert und die Änderung passt nicht mehr. Dafür einen neuen Auftrag starten.", "%s changed since the proposal and the change no longer fits. Start a new task for it."},
	"changedSince":     {"%s wurde nach dem Schreiben geändert, Rückgängig würde das überschreiben.", "%s changed after it was written; undo would overwrite that."},
	"interrupted":      {"Unterbrochen (Hansei wurde beendet).", "Interrupted (Hansei was closed)."},
	"failed":           {"KI-Lauf fehlgeschlagen: %s", "AI run failed: %s"},
	"saveFailed":       {"Der letzte Stand von „%s“ wurde nicht gespeichert und geht bei einem Neustart verloren: %v", "The latest state of “%s” was not saved and will be lost on a restart: %v"},
	"historyFailed":    {"Verlauf nicht gespeichert: %v", "History not saved: %v"},
	"noProposal":       {"Die KI hat keine Änderung vorgeschlagen.", "The AI proposed no changes."},
	"regenerate":       {"Bitte diese Änderung neu vorschlagen.", "Please propose this change again."},
	"ruleTask":         {"Nimm diese Konvention knapp als eine Zeile in %s auf, im passenden Abschnitt: %s", "Add this convention as one short line to %s, in the fitting section: %s"},
	"ruleTitle":        {"Regel aus Feedback", "Rule from feedback"},
	"repeated":         {"Du hast %d-mal Ähnliches angemerkt: „%s“. Als Regel aufnehmen?", "You gave similar feedback %d times: “%s”. Make it a rule?"},
	"findingTask":      {"Behebe diese Befunde der Prüfregel „%s“ in den genannten Notizen:\n%s", "Fix these findings of the check “%s” in the listed notes:\n%s"},
	"codenameTitle":    {"Codenamen ersetzen", "Replace code names"},
	"codenameSummary":  {"Alte Codenamen durch die aktuellen Namen ersetzt.", "Replaced old code names with the current names."},
	"codenameReason":   {"%s heißt jetzt %s.", "%s is now called %s."},
	"importSummary":    {"Aus review-queue/ übernommen.", "Imported from review-queue/."},
	"revisedReply":     {"Überarbeitet.", "Revised."},
	"localOnly":        {"%s darf nur an lokale Modelle gehen.", "%s may only be sent to local models."},
	"busy":             {"Die KI arbeitet noch an diesem Batch.", "The AI is still working on this batch."},
	"notOpen":          {"Die Datei ist schon abgeschlossen.", "The file is already finished."},
	"noRulebook":       {"Für diesen Ordner ist kein bearbeitbares Regelwerk eingetragen.", "No editable rulebook is set for this folder."},
	"noNewVersion":     {"Keine neue Version.", "No new version."},
	"unchangedFile":    {"%s unverändert", "%s unchanged"},
	"newVersion":       {"v%d · %s: %d Änderungen", "v%d · %s: %d changes"},
	"rule.secret":      {"Klartext-Secrets", "Plain-text secrets"},
	"rule.codename":    {"Alte Codenamen", "Old code names"},
	"rule.frontmatter": {"Pflicht-Frontmatter fehlt", "Required frontmatter missing"},
	"rule.review":      {"Prüfdatum zu alt", "Review date too old"},
	"rule.dead-link":   {"Tote Wikilinks", "Dead wikilinks"},
	"rule.compose":     {"Compose-Kopie im Text", "Compose copy in the text"},

	"reason.wrong-fact": {"Fakt falsch", "Wrong fact"},
	"reason.unneeded":   {"Unnötig", "Not needed"},
	"reason.too-long":   {"Zu ausführlich", "Too long"},
	"reason.rulebook":   {"Passt nicht zum Regelwerk", "Against the rulebook"},
	"reason.style":      {"Stil", "Style"},
	"reason.later":      {"Später", "Later"},
	"reason.question":   {"Rückfrage", "Question"},

	"monthLimit": {"Monatsgrenze erreicht: Die KI hat in diesem Monat %.2f von %.2f %s gekostet. Die Grenze steht in den Einstellungen.", "Monthly limit reached: the AI has cost %.2f of %.2f %s this month. The limit is in the settings."},

	"rule.docs.missing":          {"Dienst ohne Notiz", "Service without a note"},
	"rule.docs.orphan":           {"Notiz ohne Compose-Datei", "Note without a compose file"},
	"rule.docs.deprecated_live":  {"Als veraltet markiert, läuft noch", "Marked deprecated, still there"},
	"rule.docs.drift":            {"Notiz weicht von Compose ab", "Note differs from compose"},
	"rule.docs.not_deployed":     {"Stack im Repo läuft nicht", "Stack in the repo does not run"},
	"rule.docs.deployed_unknown": {"Stack läuft ohne Repo", "Stack runs without a repo"},

	"andonNoKey":        {"andon: kein Schlüssel gespeichert (hansei key set andon)", "andon: no key stored (hansei key set andon)"},
	"andonBadKey":       {"andon lehnt den Schlüssel ab (hansei key set andon)", "andon rejects the key (hansei key set andon)"},
	"andonDown":         {"andon nicht gelesen, es gilt der letzte Stand: %v", "andon not read, the last state holds: %v"},
	"andonBadHook":      {"andon kennt die Webhook-Adresse nicht (hansei key set andon-webhook)", "andon does not know the webhook address (hansei key set andon-webhook)"},
	"andonHookForm":     {"Die Webhook-Adresse beginnt mit http:// oder https://.", "The webhook address starts with http:// or https://."},
	"andonNotSent":      {"Stand nicht an andon gesendet, neuer Versuch bei der nächsten Änderung: %v", "State not sent to andon, next try with the next change: %v"},
	"localOnlyFindings": {"Diese Notizen liegen in Ordnern, die nur lokal bearbeitet werden dürfen. Wähle einen lokalen Anbieter.", "These notes lie in folders for local models only. Choose a local provider."},
	"andonNoTask":       {"Das lässt sich nicht in einer Notiz beheben, nur am Server oder im Compose-Repo.", "No note can fix this, only the server or the compose repository."},

	"andonTask.docs.missing":         {"andon findet zu diesen Stacks keine Notiz. Je Stack:\n1. Suche die Notiz, die den Dienst schon beschreibt, auch unter anderem Namen. Trage dort im Frontmatter unter `Compose` den Link zur Compose-Datei ein.\n2. Gibt es keine, schlage eine neue Notiz vor, im Ordner der anderen Dienste desselben Hosts und nach dem Muster unten. Fülle nur aus, was die Zeile des Stacks belegt: `Compose`, Gerät, Images, Ports.\nWas die Zeile nicht belegt, vor allem Fallen, Backup und Restore, bleibt leer. Frage danach mit ask_user, je neuer Notiz eine Frage; rate nicht. Je Zeile: Host/Stack | Compose-Datei | Dienste.", "Andon finds no note for these stacks. For each stack:\n1. Find the note that already describes the service, also under another name. Add the link to the compose file to its frontmatter under `Compose`.\n2. If there is none, propose a new note, in the folder of the other services of the same host and after the pattern below. Fill in only what the line of the stack proves: `Compose`, device, images, ports.\nWhat the line does not prove, above all pitfalls, backup and restore, stays empty. Ask for it with ask_user, one question per new note; do not guess. Per line: host/stack | compose file | services."},
	"andonTemplate":                  {"Muster ist die Vorlage %s; ersetze ihre Platzhalter:\n%s", "The pattern is the template %s; replace its placeholders:\n%s"},
	"andonNoTemplate":                {"Muster ist eine vorhandene Dienstnotiz, am besten desselben Hosts; übernimm Aufbau und Frontmatter-Felder, nicht den Inhalt.", "The pattern is an existing note of a service, best of the same host; take over its structure and frontmatter fields, not its content."},
	"andonTemplateGone":              {"Die Vorlage %s ist nicht lesbar (andon.template in der config.yaml): fehlt sie, oder liegt sie in keinem freigegebenen Ordner?", "The template %s cannot be read (andon.template in config.yaml): is it missing or outside the allowed folders?"},
	"andonTemplateLocal":             {"Die Vorlage %s darf nur an ein lokales Modell.", "The template %s may only go to a local model."},
	"andonTask.docs.orphan":          {"Der Link unter `Compose` im Frontmatter dieser Notizen führt zu keiner Compose-Datei. Korrigiere ihn, wenn die Notiz den richtigen nennt; frage sonst nach, ob es den Dienst noch gibt. Je Zeile: Notiz | Link.", "The link under `Compose` in the frontmatter of these notes leads to no compose file. Correct it if the note names the right one; otherwise ask whether the service still exists. Per line: note | link."},
	"andonTask.docs.deprecated_live": {"Diese Notizen sind als veraltet markiert, der Stack steht aber noch im Compose-Repo. Frage je Notiz nach, ob die Markierung falsch ist oder der Stack weg soll; ändere nur, was die Notiz selbst belegt. Je Zeile: Notiz | Host/Stack | Compose-Datei | Dienste.", "These notes are marked deprecated, but the stack is still in the compose repository. Ask for each note whether the mark is wrong or the stack should go; change only what the note itself proves. Per line: note | host/stack | compose file | services."},
	"andonTask.docs.drift":           {"Das Frontmatter dieser Notizen weicht von der Compose-Datei ab. Setze die genannten Felder auf den neuen Wert und passe Stellen im Text an, die den alten nennen. Je Zeile: Notiz | Feld: alt → neu (Quelle).", "The frontmatter of these notes differs from the compose file. Set the named fields to the new value and adjust places in the text that name the old one. Per line: note | field: old → new (source)."},
}

// T formats a catalog text.
func T(lang, key string, args ...any) string {
	pair, ok := catalog[key]
	if !ok {
		return key
	}
	text := pair[1]
	if lang == "de" {
		text = pair[0]
	}
	if len(args) == 0 {
		return text
	}
	return fmt.Sprintf(text, args...)
}
