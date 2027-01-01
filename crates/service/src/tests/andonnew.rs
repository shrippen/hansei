use std::fs;

use hansei_andon::MISSING;
use hansei_batch::Column;

use super::fake::{SECRET_NOTE, complete, missing, open_andon};
use super::*;

pub const NEW_NOTE: &str = "IT/Dienste/Regis/Kometa.md";
const TEMPLATE_NOTE: &str = "IT/Vorlagen/Dienst.md";
const TEMPLATE_TEXT: &str = "---\nGerät: \nCompose: \n---\n# {{title}}\n\n## Fallen\n\n## Restore\n\nToken: geheim-4711-abcd\n";

/// Adds a note to the vault before the service opens.
fn write_note(root: &str, rel: &str, text: &str) {
    let full = Path::new(root).join(rel);
    fs::create_dir_all(full.parent().unwrap()).unwrap();
    fs::write(full, text).unwrap();
}

/// A service without a note becomes a batch with a new file and a question. The file is
/// written only when it is accepted.
#[test]
fn new_service_note() {
    const CONTENT: &str = "---\nGerät: \"[[Regis]]\"\nCompose: https://git.example/kometa\n---\n# Kometa\n\n## Fallen\n\n## Restore\n";
    let b = open_andon(complete(vec![missing("kometa")]), |c, _, _| {
        write_note(&c.vault, TEMPLATE_NOTE, TEMPLATE_TEXT);
        c.andon.template = TEMPLATE_NOTE.into();
    });
    let s = &b.s;
    let prompt = Arc::new(Mutex::new(String::new()));
    let told = Arc::clone(&prompt);
    s.brain.swap(move |_, request, call| {
        request.prompt.clone_into(&mut locked(&told));
        call(
            "propose_edit",
            json!({"path": NEW_NOTE, "content": CONTENT, "summary": "neu"}),
        );
        call(
            "ask_user",
            json!({"question": "Kometa: Fallen und Restore?"}),
        );
        Ok("ok".into())
    });

    let sum = s.finding_batch(MISSING, "").unwrap();
    wait(s, &sum.id);
    let prompt = locked(&prompt).clone();
    let wanted = [
        "- regis/kometa | https://git.example/kometa | kometa (kometa:1, 80:80)",
        TEMPLATE_NOTE,
        "# {{title}}",
        "ask_user",
    ];
    for want in wanted {
        assert!(prompt.contains(want), "prompt misses {want:?}:\n{prompt}");
    }
    assert!(
        !prompt.contains("geheim-4711-abcd"),
        "the template's secret went to the AI"
    );

    let v = s.batch(&sum.id).unwrap();
    let files = &v.batch.files;
    assert!(
        files.len() == 1
            && files[0].path == NEW_NOTE
            && files[0].new
            && v.batch.column == Column::Feedback,
        "batch {v:?}"
    );
    let full = s.path(NEW_NOTE);
    assert!(!full.exists(), "written before it was accepted");
    accept(s, &sum.id, NEW_NOTE);
    assert_eq!(read(&full), CONTENT);
}

/// A template Hansei may not use stops the batch instead of being skipped.
#[test]
fn service_template() {
    let cases: [(&str, &str, &str, &[&str]); 4] = [
        ("none", "", "vorhandene Dienstnotiz", &[]),
        ("gone", "IT/Vorlagen/Weg.md", "nicht lesbar", &[]),
        ("blocked", SECRET_NOTE, "nicht lesbar", &[]),
        ("local", TEMPLATE_NOTE, "lokales Modell", &["IT/Vorlagen"]),
    ];
    for (name, template, want, local_only) in cases {
        let b = open_andon(complete(vec![missing("kometa")]), |c, _, _| {
            write_note(&c.vault, TEMPLATE_NOTE, TEMPLATE_TEXT);
            c.andon.template = template.into();
            c.local_only = owned(local_only);
        });
        let result = b.s.finding_batch(MISSING, "");
        if !template.is_empty() {
            let err = result.expect_err(name).to_string();
            assert!(err.contains(want), "{name}: {err}");
            assert!(locked(&b.prompts).is_empty(), "{name}: sent");
            continue;
        }
        wait(&b.s, &result.unwrap().id);
        let prompt = locked(&b.prompts)[0].clone();
        assert!(prompt.contains(want), "{name}: {prompt}");
    }
}
