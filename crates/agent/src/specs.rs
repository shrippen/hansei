//! The tools as the model sees them.

use hansei_llm::ToolSpec;
use serde_json::{Value, json};

use crate::run::Goal;

pub const LIST_NOTES: &str = "list_notes";
pub const SEARCH: &str = "search";
pub const READ_NOTE: &str = "read_note";
pub const BACKLINKS: &str = "backlinks";
pub const PROPOSE_EDIT: &str = "propose_edit";
pub const REPORT_NOTE: &str = "report_note";
pub const ASK_USER: &str = "ask_user";
pub const FINISH: &str = "finish";
pub const READ_PROPOSAL: &str = "read_proposal";

/// A JSON Schema string property.
fn text(description: &str) -> Value {
    json!({"type": "string", "description": description})
}

/// The tools of a run: all runs read, ask and finish; the goal decides the rest.
pub fn specs(goal: Goal) -> Vec<ToolSpec> {
    let mut tools = reading();
    tools.push(match goal {
        Goal::Find => report_note(),
        Goal::Propose | Goal::Revise(_) => propose_edit(),
    });
    tools.extend(ending());
    if matches!(goal, Goal::Revise(_)) {
        tools.push(ToolSpec {
            name: READ_PROPOSAL,
            description: "Read your current proposal for a note of this batch.",
            properties: json!({"path": text("note path")}),
            required: vec!["path"],
        });
    }
    tools
}

fn reading() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: LIST_NOTES,
            description: "List the note paths in a folder of the vault (only folders in scope).",
            properties: json!({
                "folder": text("folder path, e.g. 'IT/Dienste'; empty for all folders in scope"),
            }),
            required: vec![],
        },
        ToolSpec {
            name: SEARCH,
            description: "Find lines containing all given words (case-insensitive). Returns path:line: text.",
            properties: json!({
                "query": text("words to search for"),
                "folder": text("optional folder to limit the search"),
            }),
            required: vec!["query"],
        },
        ToolSpec {
            name: READ_NOTE,
            description: "Read the current content of a note from the vault.",
            properties: json!({"path": text("note path, e.g. 'IT/Geräte/Regis.md'")}),
            required: vec!["path"],
        },
        ToolSpec {
            name: BACKLINKS,
            description: "List notes that link to a note.",
            properties: json!({"path": text("note path")}),
            required: vec!["path"],
        },
    ]
}

fn propose_edit() -> ToolSpec {
    let change = json!({
        "type": "object",
        "properties": {
            "before": text("the old text of the edit, a short exact snippet (empty for pure additions)"),
            "after": text("the new text of the edit, a short exact snippet (empty for pure deletions)"),
            "reason": text("one sentence: why this edit"),
            "rule": text("the rulebook section this follows, e.g. 'Design.md › Secrets' (optional)"),
        },
        "required": ["reason"],
    });
    ToolSpec {
        name: PROPOSE_EDIT,
        description: "Propose the complete new content of one note. A human reviews it as a diff. Call again for the same path to replace your earlier proposal.",
        properties: json!({
            "path": text("note path; new notes are allowed inside the scope"),
            "content": text("the complete new content of the note"),
            "summary": text("one sentence: what changed in this note"),
            "changes": {"type": "array", "items": change, "description": "one entry per edit"},
        }),
        required: vec!["path", "content", "summary", "changes"],
    }
}

fn report_note() -> ToolSpec {
    ToolSpec {
        name: REPORT_NOTE,
        description: "Report one note the task concerns, with the reason. Changes nothing.",
        properties: json!({
            "path": text("note path"),
            "reason": text("one sentence: why this note needs work"),
        }),
        required: vec!["path", "reason"],
    }
}

fn ending() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: ASK_USER,
            description: "Ask the reviewer a short question when a fact is unclear. Do not guess instead.",
            properties: json!({"question": text("the question")}),
            required: vec!["question"],
        },
        ToolSpec {
            name: FINISH,
            description: "Finish the run. Call exactly once at the end.",
            properties: json!({
                "title": text("short title of the batch, at most 6 words"),
                "topic": text("one-word topic, e.g. Secrets, Netzwerk, Backup"),
                "summary": text("at most two sentences"),
                "reply": text("answer to the reviewer's feedback (revisions only)"),
            }),
            required: vec!["title", "topic", "summary"],
        },
    ]
}
