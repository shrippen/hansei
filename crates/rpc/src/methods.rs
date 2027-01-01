//! The methods by name; the KDE app and scripts use these names.

use hansei_batch::Decision;
use hansei_diff::Mode;
use hansei_service::{Api, Error, Freshness, Layout, Secrets, Verdict};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::VERSION;
use crate::wire::{Code, Failure};

/// Reads the parameters and calls the service.
pub type Handler = fn(&dyn Api, Value) -> Result<Value, Failure>;

const NAME: &str = "hansei";
const UNIFIED: &str = "unified";

#[derive(Default, Deserialize)]
#[serde(default)]
struct Id {
    id: String,
}

/// Everything that concerns a file of a batch; each method uses its part.
#[derive(Default, Deserialize)]
#[serde(default)]
struct FileParams {
    id: String,
    path: String,
    mode: String,
    context: i64,
    reveal: bool,
    hunk: String,
    reason: String,
    text: String,
    content: String,
    n: usize,
    from: usize,
    to: usize,
}

impl FileParams {
    fn layout(&self) -> Layout {
        let mode = if self.mode == UNIFIED {
            Mode::Unified
        } else {
            Mode::Split
        };
        Layout {
            mode,
            context: self.context,
        }
    }

    fn secrets(&self) -> Secrets {
        if self.reveal {
            Secrets::Revealed
        } else {
            Secrets::Masked
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Refresh {
    refresh: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Limit {
    limit: i64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Judgement {
    id: String,
    sid: String,
    accept: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct OfRule {
    rule: String,
    provider: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Name {
    name: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Reference {
    #[serde(rename = "ref")]
    reference: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct OfVersion {
    version: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Key {
    provider: String,
    key: String,
}

/// A decision must be named: a missing one would take the last one back.
#[derive(Deserialize)]
struct Decided {
    decision: Decision,
}

pub const METHODS: &[(&str, Handler)] = &[
    ("hello", |_, _| {
        Ok(json!({ "protocol": VERSION, "name": NAME }))
    }),
    ("status", |api, _| reply(api.status())),
    ("home", |api, _| reply(api.home())),
    ("findings", |api, params| {
        let freshness = if read::<Refresh>(params)?.refresh {
            Freshness::Fresh
        } else {
            Freshness::Cached
        };
        reply(api.findings(freshness))
    }),
    ("batches", |api, _| reply(api.batches())),
    ("batch", |api, params| {
        reply(api.batch(&read::<Id>(params)?.id))
    }),
    ("file", |api, params| {
        let p: FileParams = read(params)?;
        reply(api.file(&p.id, &p.path, p.layout(), p.secrets()))
    }),
    ("compare", |api, params| {
        let p: FileParams = read(params)?;
        reply(api.compare(&p.id, &p.path, p.from, p.to, p.layout()))
    }),
    ("decide", |api, params| {
        let Decided { decision } = read(params.clone())?;
        let p: FileParams = read(params)?;
        reply(api.decide(&p.id, &p.path, &p.hunk, decision, &p.reason))
    }),
    ("decideFile", |api, params| {
        let Decided { decision } = read(params.clone())?;
        let p: FileParams = read(params)?;
        reply(api.decide_file(&p.id, &p.path, decision))
    }),
    ("editHunk", |api, params| {
        let p: FileParams = read(params)?;
        reply(api.edit_hunk(&p.id, &p.path, &p.hunk, &p.text))
    }),
    ("editFile", |api, params| {
        let p: FileParams = read(params)?;
        reply(api.edit_file(&p.id, &p.path, &p.content))
    }),
    ("setVersion", |api, params| {
        let p: FileParams = read(params)?;
        reply(api.set_version(&p.id, &p.path, p.n))
    }),
    ("reopen", |api, params| {
        let p: FileParams = read(params)?;
        reply(api.reopen(&p.id, &p.path))
    }),
    ("undoFile", |api, params| {
        let p: FileParams = read(params)?;
        reply(api.undo_file(&p.id, &p.path))
    }),
    ("undoBatch", |api, params| {
        reply(api.undo_batch(&read::<Id>(params)?.id))
    }),
    ("journal", |api, params| {
        let limit = read::<Limit>(params)?.limit;
        reply(api.journal(usize::try_from(limit).unwrap_or(0)))
    }),
    ("journalDiff", |api, params| {
        reply(api.journal_diff(&read::<Id>(params)?.id))
    }),
    ("discard", |api, params| {
        done(api.discard(&read::<Id>(params)?.id))
    }),
    ("cancel", |api, params| {
        done(api.cancel(&read::<Id>(params)?.id))
    }),
    ("task", |api, params| reply(api.task(read(params)?))),
    ("estimate", |api, params| {
        reply(api.estimate(&read(params)?))
    }),
    ("feedback", |api, params| reply(api.feedback(read(params)?))),
    ("regenerate", |api, params| {
        let p: FileParams = read(params)?;
        reply(api.regenerate(&p.id, &p.path, &p.hunk))
    }),
    ("suggestion", |api, params| {
        let p: Judgement = read(params)?;
        let verdict = if p.accept {
            Verdict::Accept
        } else {
            Verdict::Dismiss
        };
        reply(api.suggestion(&p.id, &p.sid, verdict))
    }),
    ("fromFinding", |api, params| {
        let p: OfRule = read(params)?;
        reply(api.finding_batch(&p.rule, &p.provider))
    }),
    ("import", |api, _| {
        reply(api.import().map(|count| json!({ "imported": count })))
    }),
    ("settings", |api, _| reply(api.settings())),
    ("setSettings", |api, params| {
        reply(api.set_settings(read(params)?))
    }),
    ("setKey", |api, params| {
        let p: Key = read(params)?;
        done(api.set_key(&p.provider, &p.key))
    }),
    ("checkProvider", |api, params| {
        reply(Ok(api.check_provider(&read::<Name>(params)?.name)))
    }),
    ("ruleSection", |api, params| {
        reply(api.rule_section(&read::<Reference>(params)?.reference))
    }),
    ("dismissUpdate", |api, params| {
        done(api.dismiss_update(&read::<OfVersion>(params)?.version))
    }),
];

pub fn handler(name: &str) -> Option<Handler> {
    let found = METHODS.iter().find(|(method, _)| *method == name);
    found.map(|(_, handler)| *handler)
}

/// Reads parameters. A missing or null one is its default: QML sends null for what is not
/// set.
fn read<T: DeserializeOwned>(mut params: Value) -> Result<T, Failure> {
    drop_nulls(&mut params);
    if params.is_null() {
        params = json!({});
    }
    serde_json::from_value(params).map_err(|e| Failure::new(Code::Params, e.to_string()))
}

fn drop_nulls(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            fields.retain(|_, field| !field.is_null());
            fields.values_mut().for_each(drop_nulls);
        }
        Value::Array(items) => items.iter_mut().for_each(drop_nulls),
        _ => {}
    }
}

fn reply(result: Result<impl Serialize, Error>) -> Result<Value, Failure> {
    let failed = |message| Failure::new(Code::Internal, message);
    let result = result.map_err(|e| failed(e.to_string()))?;
    serde_json::to_value(result).map_err(|e| failed(e.to_string()))
}

fn done(result: Result<(), Error>) -> Result<Value, Failure> {
    reply(result.map(|()| json!({ "ok": true })))
}
