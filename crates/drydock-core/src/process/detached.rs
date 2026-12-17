//! The two files a detached child writes its output to.

use std::fmt;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Stdio;

use crate::error::{Error, Result};

fn file_error(path: &Path, e: impl fmt::Display) -> Error {
    Error::failure(format!("{}: {e}", path.display()))
}

// The two files of a detached child, private and empty, with `out` locked: the file that holds
// the lock, and the child's standard output and error. They are emptied only once the lock is
// held: a child of an earlier run may still be writing to them.
pub(super) fn logs(out: &Path, err: &Path) -> Result<(File, Stdio, Stdio)> {
    let open = |path: &Path| {
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .mode(0o600)
            .open(path)
            .map_err(|e| file_error(path, e))
    };
    let (out_file, err_file) = (open(out)?, open(err)?);
    match out_file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            return Err(Error::failure(format!(
                "a program of an earlier run still holds {}",
                out.display()
            )));
        }
        Err(TryLockError::Error(e)) => return Err(file_error(out, e)),
    }
    out_file.set_len(0).map_err(|e| file_error(out, e))?;
    err_file.set_len(0).map_err(|e| file_error(err, e))?;
    let stdout = Stdio::from(out_file.try_clone().map_err(|e| file_error(out, e))?);
    Ok((out_file, stdout, Stdio::from(err_file)))
}

pub(super) fn read_and_remove(path: &Path) -> Result<Vec<u8>> {
    let bytes = fs::read(path).map_err(|e| file_error(path, e))?;
    let _ = fs::remove_file(path);
    Ok(bytes)
}
