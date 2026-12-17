//! Writing a file so a reader sees the old content or the new, never half of it.

use std::fs::{self, DirBuilder, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

use crate::error::{Error, Result};

/// The text of `path`, or `None` when there is no such file.
pub fn read_optional(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::failure(format!(
            "cannot read {}: {e}",
            path.display()
        ))),
    }
}

/// Removes `path`; there being no such file is fine.
pub fn remove_optional(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(Error::failure(format!(
            "cannot remove {}: {e}",
            path.display()
        ))),
        _ => Ok(()),
    }
}

/// Writes `bytes` to a new file beside `path` with exactly `file_mode`, syncs it and renames
/// it over `path`, so whatever was at `path` (a file or a link) is replaced and never
/// followed. Missing folders are made with `dir_mode`; existing ones keep theirs.
pub fn write_atomic(path: &Path, bytes: &[u8], file_mode: u32, dir_mode: u32) -> Result<()> {
    let fail = |why: &dyn std::fmt::Display| {
        Error::failure(format!("cannot write {}: {why}", path.display()))
    };
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(fail(&"not a file path"));
    };
    DirBuilder::new()
        .recursive(true)
        .mode(dir_mode)
        .create(dir)
        .map_err(|e| fail(&e))?;
    let temporary = dir.join(format!(
        ".{}.tmp-{}",
        name.to_string_lossy(),
        std::process::id()
    ));
    // A leftover of a crashed run with the same process id.
    let _ = fs::remove_file(&temporary);
    let written = (|| -> io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(file_mode)
            .open(&temporary)?;
        // The mode given to `open` is cut by the umask; this one is exact.
        file.set_permissions(Permissions::from_mode(file_mode))?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temporary, path)
    })();
    if let Err(e) = written {
        let _ = fs::remove_file(&temporary);
        return Err(fail(&e));
    }
    Ok(())
}
