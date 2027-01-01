//! Note paths as text: what a valid one looks like, and its parts.

use crate::Error;

pub const NOTE_EXT: &str = ".md";

/// Rejects absolute paths, parent references, hidden parts and files that are no Markdown.
pub fn check_path(rel: &str) -> Result<(), Error> {
    if rel.contains(['\\', '\0']) || !rel.ends_with(NOTE_EXT) {
        return Err(Error::BadPath);
    }
    // An empty part means an absolute path or a doubled slash, a leading dot "." and ".." too.
    if rel
        .split('/')
        .any(|part| part.is_empty() || part.starts_with('.'))
    {
        return Err(Error::BadPath);
    }
    Ok(())
}

/// The last part of a path: "IT/Dienste/a.md" → "a.md".
pub fn base(path: &str) -> &str {
    let path = path.trim_end_matches('/');
    path.rsplit('/').next().unwrap_or(path)
}

/// The title of a note: "IT/Nebelhorn.md" → "Nebelhorn".
pub fn title(path: &str) -> &str {
    let base = base(path);
    base.strip_suffix(NOTE_EXT).unwrap_or(base)
}

/// The key a link finds a note by: its title in lower case.
pub fn link_key(path: &str) -> String {
    title(path).to_lowercase()
}
