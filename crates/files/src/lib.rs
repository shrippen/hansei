//! Writes files so that a crash never leaves half of one: into a temporary file next to the
//! target, which is then renamed over it. The content is on the disk before the rename, so a
//! power cut leaves the old file or the new one, never an empty one.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// Rights of Hansei's own files: they may quote private notes.
pub const PRIVATE_FILE: u32 = 0o600;
/// Rights of Hansei's own folders.
pub const PRIVATE_DIR: u32 = 0o700;

/// Creates a folder and its parents.
pub fn create_dir(dir: &Path, mode: u32) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(mode).create(dir)
}

/// Replaces the file at `path` with `content`; the folder must exist.
pub fn write(path: &Path, content: &[u8], mode: u32) -> io::Result<()> {
    write_via(path, &suffixed(path), content, mode)
}

/// Like [`write`], with a temporary file the caller names, e.g. one the vault's other
/// programs ignore.
pub fn write_via(path: &Path, tmp: &Path, content: &[u8], mode: u32) -> io::Result<()> {
    let written = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(mode)
        .open(tmp)
        .and_then(|mut file| {
            file.write_all(content)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(tmp, path));
    if written.is_err() {
        let _ = fs::remove_file(tmp);
    }
    written
}

/// `settings.yaml` → `settings.yaml.tmp`
fn suffixed(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".tmp");
    PathBuf::from(name)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn replaces_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.yaml");
        write(&path, b"old", PRIVATE_FILE).unwrap();
        write(&path, b"new", PRIVATE_FILE).unwrap();

        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            PRIVATE_FILE
        );
        assert_eq!(
            fs::read_dir(dir.path()).unwrap().count(),
            1,
            "the temporary file is left over"
        );
    }

    #[test]
    fn leaves_nothing_when_it_fails() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("taken");
        fs::create_dir_all(target.join("full")).unwrap();

        assert!(write(&target, b"x", PRIVATE_FILE).is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
