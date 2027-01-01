//! Reads the folder of the old review tool: review-queue/{batch}/{path}.proposed, comments in
//! {path}.review.json next to it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::{fs, io};

use jiff::Timestamp;
use serde::Deserialize;

use crate::{Author, Batch, File, Message, Scope, Source, Status, Version, new_id};

const PROPOSED: &str = ".proposed";
const REVIEW: &str = ".review.json";

/// The status file of the old tool.
#[derive(Deserialize)]
struct Review {
    #[serde(default)]
    comments: Vec<Comment>,
}

#[derive(Deserialize)]
struct Comment {
    #[serde(default)]
    author: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    timestamp: Timestamp,
}

/// One batch per sub folder with changes. Folders in `known` were imported before; a note that
/// `read` rejects or that is no text is left out.
pub fn legacy_batches<E>(
    queue: &Path,
    read: impl Fn(&str) -> Result<Option<String>, E>,
    known: &HashSet<String>,
) -> io::Result<Vec<Batch>> {
    let mut out = Vec::new();
    for dir in sorted_entries(queue)?
        .into_iter()
        .filter(|path| path.is_dir())
    {
        if known.contains(dir.to_string_lossy().as_ref()) {
            continue;
        }
        let batch = legacy_batch(&dir, &read)?;
        if !batch.files.is_empty() {
            out.push(batch);
        }
    }
    Ok(out)
}

fn legacy_batch<E>(
    dir: &Path,
    read: &impl Fn(&str) -> Result<Option<String>, E>,
) -> io::Result<Batch> {
    let name = dir
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let title = title(&name);
    let now = Timestamp::now();
    let mut batch = Batch {
        id: new_id(),
        topic: title.rsplit(' ').next().unwrap_or(&title).to_owned(),
        title,
        instruction: name,
        source: Source::Import,
        status: Status::Review,
        created: now,
        updated: now,
        import_dir: dir.to_string_lossy().into_owned(),
        ..Batch::default()
    };

    let mut sources = Vec::new();
    for proposed in proposals(dir) {
        let Some(rel) = proposed.strip_prefix(dir).ok().and_then(Path::to_str) else {
            continue;
        };
        let rel = rel.strip_suffix(PROPOSED).unwrap_or(rel).to_owned();
        // Also if it is left out below or gone: the old tool read it.
        sources.push(rel.clone());
        let Ok(base) = read(&rel) else {
            continue;
        };
        let content = match fs::read_to_string(&proposed) {
            Err(error) if error.kind() == io::ErrorKind::InvalidData => continue,
            result => result?,
        };
        let Some(file) = legacy_file(&rel, base, content) else {
            continue; // already in the vault
        };
        batch.files.push(file);
        add_comments(&mut batch, &dir.join(format!("{rel}{REVIEW}")), &rel);
    }
    batch.sources = Some(sources);
    Ok(batch)
}

fn legacy_file(rel: &str, base: Option<String>, content: String) -> Option<File> {
    let exists = base.is_some();
    let base = base.unwrap_or_default();
    if !hansei_diff::compare(&base, &content).changed() {
        return None;
    }
    let base_hash = hansei_vault::hash(&base);
    let mut file = File {
        path: rel.to_owned(),
        base,
        base_hash,
        exists,
        ..File::default()
    };
    file.add_version(Version {
        content,
        author: Author::Import,
        note: "review-queue".into(),
        ..Version::default()
    });
    Some(file)
}

/// Every proposal below a folder, sorted by path.
fn proposals(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut open = vec![dir.to_owned()];
    while let Some(dir) = open.pop() {
        for path in sorted_entries(&dir).unwrap_or_default() {
            if path.is_dir() && !path.is_symlink() {
                open.push(path);
            } else if path.to_string_lossy().ends_with(PROPOSED) {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

fn sorted_entries(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut out = fs::read_dir(dir)?
        .map(|entry| Ok(entry?.path()))
        .collect::<io::Result<Vec<_>>>()?;
    out.sort();
    Ok(out)
}

/// Moves the old comments into the thread.
fn add_comments(batch: &mut Batch, path: &Path, rel: &str) {
    let Some(review) = fs::read(path)
        .ok()
        .and_then(|raw| serde_json::from_slice::<Review>(&raw).ok())
    else {
        return;
    };
    for comment in review.comments {
        batch.add_message(Message {
            role: if comment.author == "user" {
                Author::User
            } else {
                Author::Ai
            },
            text: comment.text,
            scope: Scope::File,
            path: rel.to_owned(),
            created: comment.timestamp,
            ..Message::default()
        });
    }
}

/// "batch-a-secrets" → "Secrets": the letter only numbered the batches.
fn title(name: &str) -> String {
    let plain = name.strip_prefix("batch-").unwrap_or(name);
    let mut parts: Vec<&str> = plain.split('-').collect();
    if parts.len() > 1 && parts[0].len() == 1 {
        parts.remove(0);
    }
    let text = parts.join(" ");
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => name.to_owned(),
    }
}
