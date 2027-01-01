//! What a scan of the vault found: the allowed notes with their text, and the names of the
//! others, so that links to them can be told from dead ones.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, DirEntry};
use std::path::Path;
use std::sync::Arc;

use crate::note::Note;
use crate::path::{self, NOTE_EXT};
use crate::scope::Scope;

#[derive(Default)]
pub struct Index {
    pub notes: BTreeMap<String, Arc<Note>>,
    pub contents: BTreeMap<String, Arc<str>>,
    pub backlinks: HashMap<String, Vec<String>>,
    /// Link key → paths of all notes that are not blocked.
    names: HashMap<String, Vec<String>>,
    /// Lower-case file names of all that is not blocked (attachments).
    files: HashSet<String>,
    /// Link keys inside blocked folders, never exposed.
    hidden: HashSet<String>,
}

impl Index {
    /// Walks the vault; what cannot be read is left out.
    pub fn scan(root: &Path, scope: &Scope) -> Self {
        let mut index = Self::default();
        index.scan_dir(root, "", scope);
        index.link_back();
        index
    }

    fn scan_dir(&mut self, dir: &Path, parent: &str, scope: &Scope) {
        for (name, entry) in visible_entries(dir) {
            let rel = if parent.is_empty() {
                name
            } else {
                format!("{parent}/{name}")
            };
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => self.scan_dir(&entry.path(), &rel, scope),
                Ok(kind) if kind.is_file() => self.scan_file(&entry.path(), &rel, scope),
                _ => {} // links could lead out of the vault
            }
        }
    }

    fn scan_file(&mut self, file: &Path, rel: &str, scope: &Scope) {
        if scope.blocks(rel) {
            self.hidden.insert(path::link_key(rel));
            return;
        }
        self.add_name(rel);
        if !rel.ends_with(NOTE_EXT) || !scope.allows(rel) {
            return;
        }
        if let Ok(content) = fs::read_to_string(file) {
            self.add_note(rel, &content);
        }
    }

    fn add_name(&mut self, rel: &str) {
        self.files.insert(path::base(rel).to_lowercase());
        if !rel.ends_with(NOTE_EXT) {
            return;
        }
        let paths = self.names.entry(path::link_key(rel)).or_default();
        if !paths.iter().any(|known| known == rel) {
            paths.push(rel.to_owned());
        }
    }

    fn add_note(&mut self, rel: &str, content: &str) {
        self.notes
            .insert(rel.to_owned(), Arc::new(Note::parse(rel, content)));
        self.contents.insert(rel.to_owned(), content.into());
    }

    /// Takes over a note that was just written.
    pub fn update(&mut self, rel: &str, content: &str) {
        self.add_name(rel);
        self.add_note(rel, content);
        self.link_back();
    }

    pub fn remove(&mut self, rel: &str) {
        self.notes.remove(rel);
        self.contents.remove(rel);
    }

    /// Maps each note to the allowed notes that link to it.
    fn link_back(&mut self) {
        let mut backlinks: HashMap<String, Vec<String>> = HashMap::new();
        for (from, note) in &self.notes {
            for target in note.links.iter().filter_map(|link| self.resolve(link)) {
                backlinks
                    .entry(target.to_owned())
                    .or_default()
                    .push(from.clone());
            }
        }
        self.backlinks = backlinks;
    }

    /// The note a wikilink means.
    pub fn resolve(&self, target: &str) -> Option<&str> {
        let target = target.trim();
        let target = target.strip_suffix(NOTE_EXT).unwrap_or(target).trim();
        if target.is_empty() {
            return None;
        }
        let found = self.names.get(&path::base(target).to_lowercase())?;

        // Links with a folder part must match the end of the path (Obsidian's resolution).
        if target.contains('/') {
            let suffix = format!("{}{NOTE_EXT}", target.to_lowercase());
            return found
                .iter()
                .find(|path| path.to_lowercase().ends_with(&suffix))
                .map(String::as_str);
        }
        found
            .iter()
            .min_by_key(|path| (path.len(), path.as_str()))
            .map(String::as_str)
    }

    /// Whether a wikilink points to anything: a note, an attachment or a blocked note.
    pub fn link_exists(&self, target: &str) -> bool {
        let name = path::base(target.trim()).to_lowercase();
        if let Some((stem, _)) = name.rsplit_once('.').filter(|(_, ext)| *ext != "md") {
            // A blocked attachment is known by its whole name, a blocked note without ".md".
            return self.files.contains(&name)
                || self.hidden.contains(&name)
                || self.hidden.contains(stem);
        }
        self.resolve(target).is_some() || self.hidden.contains(path::title(&name))
    }
}

/// The entries of a folder by name, without hidden ones (.obsidian, .git, .trash).
pub fn visible_entries(dir: &Path) -> Vec<(String, DirEntry)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let named = |entry: DirEntry| {
        entry
            .file_name()
            .into_string()
            .ok()
            .map(|name| (name, entry))
    };
    let mut out: Vec<_> = entries
        .flatten()
        .filter_map(named)
        .filter(|(name, _)| !name.starts_with('.'))
        .collect();
    out.sort_by(|(a, _), (b, _)| a.cmp(b));
    out
}
