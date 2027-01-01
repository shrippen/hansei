//! Reads and writes the Obsidian vault within the configured folders.
//!
//! ```text
//! allowed   indexed, readable, writable, visible to the AI
//! other     only the file name is known (to resolve wikilinks), content never read
//! blocked   never read, never shown; names are kept privately so links into
//!           blocked notes do not count as dead links
//! ```

mod index;
mod note;
mod path;
mod scope;
#[cfg(test)]
mod tests;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard};
use std::time::Instant;
use std::{fs, io};

use hansei_config::Config;
use index::{Index, visible_entries};
pub use note::{Fields, Note, front_string, frontmatter, hash, links};
pub use path::check_path;
use scope::{Scope, in_any};

const FILE_MODE: u32 = 0o644;
const DIR_MODE: u32 = 0o755;
const MODE_BITS: u32 = 0o777;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The path is not in an allowed folder or is blocked.
    #[error("vault: note is outside the allowed folders")]
    OutOfScope,
    /// The path is no plain relative Markdown path.
    #[error("vault: invalid note path")]
    BadPath,
    #[error("vault: {0} is not a folder")]
    NoFolder(PathBuf),
    #[error("vault: {0}")]
    Io(#[from] io::Error),
}

/// One line a search found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub path: String,
    /// From 1.
    pub line: usize,
    pub text: String,
}

/// A folder of the vault with what the scope says about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    /// E.g. "IT/Dienste".
    pub path: String,
    pub allowed: bool,
    pub blocked: bool,
    pub local_only: bool,
}

/// The view on the vault folder within its scope.
pub struct Vault {
    root: PathBuf,
    /// Swapped as a whole when the settings change.
    scope: RwLock<Arc<Scope>>,
    index: RwLock<Index>,
    scanned: RwLock<Option<Instant>>,
}

impl Vault {
    /// Prepares a vault; call [`Vault::scan`] before use.
    pub fn open(config: &Config) -> Result<Self, Error> {
        let root = PathBuf::from(&config.vault);
        if !fs::metadata(&root)?.is_dir() {
            return Err(Error::NoFolder(root));
        }
        let scope = RwLock::new(Arc::new(Scope::new(config)));
        Ok(Self {
            root,
            scope,
            index: RwLock::default(),
            scanned: RwLock::default(),
        })
    }

    /// Takes the folder lists from the settings; call [`Vault::scan`] afterwards.
    pub fn set_scope(&self, config: &Config) {
        *self.scope.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(Scope::new(config));
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// When the last scan ended.
    pub fn scanned(&self) -> Option<Instant> {
        *self.scanned.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// Walks the vault and rebuilds the index.
    pub fn scan(&self) {
        let index = Index::scan(&self.root, &self.scope());
        *self.index.write().unwrap_or_else(PoisonError::into_inner) = index;
        *self.scanned.write().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
    }

    fn scope(&self) -> Arc<Scope> {
        self.scope
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn index(&self) -> RwLockReadGuard<'_, Index> {
        self.index.read().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What the index knows.
impl Vault {
    /// All allowed notes sorted by path.
    pub fn notes(&self) -> Vec<Arc<Note>> {
        self.index().notes.values().cloned().collect()
    }

    pub fn note(&self, rel: &str) -> Option<Arc<Note>> {
        self.index().notes.get(rel).cloned()
    }

    /// The text of an allowed note as of the last scan.
    pub fn content(&self, rel: &str) -> Option<Arc<str>> {
        self.index().contents.get(rel).cloned()
    }

    /// The allowed notes that link to `rel`.
    pub fn backlinks(&self, rel: &str) -> Vec<String> {
        self.index().backlinks.get(rel).cloned().unwrap_or_default()
    }

    /// The path of the note a wikilink means. It may be out of scope: check before reading.
    pub fn resolve(&self, target: &str) -> Option<String> {
        self.index().resolve(target).map(str::to_owned)
    }

    /// Whether a wikilink points to anything: a note, an attachment or a blocked note.
    pub fn link_exists(&self, target: &str) -> bool {
        self.index().link_exists(target)
    }

    /// Finds lines that hold all words of the query, in any case; the path counts as part of
    /// each line. No folders: all notes; limit 0: all hits.
    pub fn search(&self, query: &str, within: &[String], limit: usize) -> Vec<Hit> {
        let query = query.to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        if words.is_empty() {
            return Vec::new();
        }

        let index = self.index();
        let contents = index
            .contents
            .iter()
            .filter(|(path, _)| within.is_empty() || in_any(path, within));
        let hits = contents.flat_map(|(path, content)| {
            let lower_path = path.to_lowercase();
            let words = &words;
            content.lines().enumerate().filter_map(move |(at, text)| {
                let line = format!("{} {lower_path}", text.to_lowercase());
                let hit = || Hit {
                    path: path.clone(),
                    line: at + 1,
                    text: text.trim().to_owned(),
                };
                words.iter().all(|word| line.contains(word)).then(hit)
            })
        });
        hits.take(if limit == 0 { usize::MAX } else { limit })
            .collect()
    }
}

/// What the scope says.
impl Vault {
    /// Whether a note may be read and written.
    pub fn allowed(&self, rel: &str) -> bool {
        check_path(rel).is_ok() && self.scope().allows(rel)
    }

    /// Whether a note may only be sent to local models.
    pub fn is_local_only(&self, rel: &str) -> bool {
        self.scope().is_local_only(rel)
    }

    /// The folders of the vault down to `depth` levels, each parent before its children. A
    /// blocked folder appears itself, but nothing below it is read, not even the names.
    pub fn folders(&self, depth: usize) -> Vec<Folder> {
        let mut out = Vec::new();
        self.list_folders("", depth, &self.scope(), &mut out);
        out
    }

    fn list_folders(&self, parent: &str, depth: usize, scope: &Scope, out: &mut Vec<Folder>) {
        if depth == 0 {
            return;
        }
        for (name, entry) in visible_entries(&self.root.join(parent)) {
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let path = if parent.is_empty() {
                name
            } else {
                format!("{parent}/{name}")
            };
            let blocked = scope.blocks(&path);
            out.push(Folder {
                allowed: scope.allows(&path),
                local_only: scope.is_local_only(&path),
                path: path.clone(),
                blocked,
            });
            if !blocked {
                self.list_folders(&path, depth - 1, scope, out);
            }
        }
    }
}

/// Access to the files.
impl Vault {
    /// The present text of an allowed note; None if it does not exist yet.
    pub fn read(&self, rel: &str) -> Result<Option<String>, Error> {
        match fs::read_to_string(self.guard(rel)?) {
            Ok(content) => Ok(Some(content)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// Reads a rulebook note. It may lie outside the allowed folders, but never in a blocked one.
    pub fn read_rule(&self, rel: &str) -> Result<String, Error> {
        check_path(rel)?;
        if self.scope().blocks(rel) {
            return Err(Error::OutOfScope);
        }
        Ok(fs::read_to_string(self.inside(rel)?)?)
    }

    /// Replaces a note, or creates it with its folders.
    pub fn write(&self, rel: &str, content: &str) -> Result<(), Error> {
        let full = self.guard(rel)?;
        let mode =
            fs::metadata(&full).map_or(FILE_MODE, |meta| meta.permissions().mode() & MODE_BITS);
        if let Some(dir) = full.parent() {
            hansei_files::create_dir(dir, DIR_MODE)?;
        }
        // Hidden, so Obsidian does not show it.
        let tmp = full.with_file_name(format!(".{}.hansei-tmp", path::base(rel)));
        hansei_files::write_via(&full, &tmp, content.as_bytes(), mode)?;
        self.index
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .update(rel, content);
        Ok(())
    }

    /// Deletes a note; only to undo its creation.
    pub fn remove(&self, rel: &str) -> Result<(), Error> {
        match fs::remove_file(self.guard(rel)?) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        self.index
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(rel);
        Ok(())
    }

    /// The file of a note that may be read and written.
    fn guard(&self, rel: &str) -> Result<PathBuf, Error> {
        check_path(rel)?;
        if !self.scope().allows(rel) {
            return Err(Error::OutOfScope);
        }
        self.inside(rel)
    }

    /// The file of a note, unless a symbolic link leads out of the vault.
    fn inside(&self, rel: &str) -> Result<PathBuf, Error> {
        let full = self.root.join(rel);
        // The folder may be new: check the nearest one that exists.
        let dir = full
            .ancestors()
            .skip(1)
            .find(|dir| dir.symlink_metadata().is_ok())
            .unwrap_or(&self.root);
        if !fs::canonicalize(dir)?.starts_with(fs::canonicalize(&self.root)?) {
            return Err(Error::OutOfScope);
        }
        if full.symlink_metadata().is_ok_and(|meta| meta.is_symlink()) {
            return Err(Error::OutOfScope);
        }
        Ok(full)
    }
}
