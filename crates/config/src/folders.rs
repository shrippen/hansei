//! Folder names as the settings hold them: relative to the vault, without slashes at the ends.

use std::collections::BTreeSet;

/// Whether `rel` lies in `folder` (folder "" is the vault root).
/// Example: "IT/Dienste/a.md" lies in "IT", "ITX/a.md" does not.
pub fn within(rel: &str, folder: &str) -> bool {
    if folder.is_empty() {
        return true;
    }
    rel.strip_prefix(folder)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Cleaned, sorted, each once; the vault root is no folder of a list.
pub fn clean_folders(folders: &[String]) -> Vec<String> {
    let cleaned: BTreeSet<String> = folders
        .iter()
        .map(|f| clean_folder(f))
        .filter(|f| !f.is_empty())
        .collect();
    cleaned.into_iter().collect()
}

/// Resolves "." and ".." and drops needless slashes, e.g. " /IT//Dienste/../Geräte/ " → "IT/Geräte".
pub fn clean_folder(folder: &str) -> String {
    let folder = folder.trim();
    let rooted = folder.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in folder.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            ".." if rooted => {}
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

/// "~/Notizen" → "/home/emi/Notizen"
pub fn expand_home(path: &str) -> String {
    match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => crate::home()
            .join(rest.trim_start_matches('/'))
            .to_string_lossy()
            .trim_end_matches('/')
            .to_owned(),
        _ => path.to_owned(),
    }
}
