//! The journal: one line per start and finish of a step that a rerun must be able to finish.
//!
//! A line is `starting <what>` or `done <what>`. A step is open when its `starting` has no
//! later `done`: the run that wrote it died, or the step failed, so the next run repeats it.
//! Root writes the file, one whole line at a time; anything else in it is a mistake that a
//! person should look at, so a bad line is an error and not skipped.

use std::collections::BTreeSet;
use std::fs::{self, DirBuilder, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use drydock_core::error::{Error, Result};
use drydock_core::files;

pub struct Journal {
    path: PathBuf,
}

/// A step's name is not empty and has no control character.
fn valid(what: &str) -> bool {
    !what.is_empty() && !what.chars().any(char::is_control)
}

/// The open steps in the order of the line that opened each (its last `starting`).
fn open_lines(text: &str, path: &Path) -> Result<Vec<String>> {
    let mut open: Vec<String> = Vec::new();
    for (n, line) in text.split_inclusive('\n').enumerate() {
        let bad = || {
            Error::failure(format!(
                "{}:{}: not a journal line (expected `starting <what>` or `done <what>`)",
                path.display(),
                n + 1
            ))
        };
        let line = line.strip_suffix('\n').ok_or_else(bad)?;
        let (word, what) = line.split_once(' ').ok_or_else(bad)?;
        if !valid(what) {
            return Err(bad());
        }
        open.retain(|w| w != what);
        match word {
            "starting" => open.push(what.to_owned()),
            "done" => {}
            _ => return Err(bad()),
        }
    }
    Ok(open)
}

impl Journal {
    pub fn new(path: PathBuf) -> Journal {
        Journal { path }
    }

    fn read(&self) -> Result<Vec<String>> {
        match fs::read_to_string(&self.path) {
            Ok(text) => open_lines(&text, &self.path),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(self.io(&e)),
        }
    }

    fn io(&self, e: &dyn std::fmt::Display) -> Error {
        Error::failure(format!("{}: {e}", self.path.display()))
    }

    /// Every step with a `starting` and no later `done`.
    pub fn open_steps(&self) -> Result<BTreeSet<String>> {
        Ok(self.read()?.into_iter().collect())
    }

    /// Appends `starting <what>` unless it is already open.
    pub fn start(&self, what: &str) -> Result<()> {
        self.append("starting", what, true)
    }

    /// Appends `done <what>` when it is open.
    pub fn done(&self, what: &str) -> Result<()> {
        self.append("done", what, false)
    }

    fn append(&self, word: &str, what: &str, want_open: bool) -> Result<()> {
        if !valid(what) {
            return Err(Error::failure(format!(
                "journal: cannot write a step named {what:?}"
            )));
        }
        if self.read()?.iter().any(|w| w == what) == want_open {
            return Ok(());
        }
        let line = format!("{word} {what}\n");
        let written = (|| -> io::Result<()> {
            if let Some(dir) = self.path.parent() {
                DirBuilder::new().recursive(true).mode(0o755).create(dir)?;
            }
            let mut file = OpenOptions::new()
                .append(true)
                .create(true)
                .mode(0o644)
                .open(&self.path)?;
            // The mode given to `open` is cut by the umask; this one is exact.
            file.set_permissions(Permissions::from_mode(0o644))?;
            file.write_all(line.as_bytes())?;
            file.sync_all()
        })();
        written.map_err(|e| self.io(&e))
    }

    /// Rewrites the file to its open starts, or removes it when none is open.
    pub fn compact(&self) -> Result<()> {
        let open = self.read()?;
        if open.is_empty() {
            return match fs::remove_file(&self.path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(self.io(&e)),
                _ => Ok(()),
            };
        }
        let text: String = open.iter().map(|w| format!("starting {w}\n")).collect();
        files::write_atomic(&self.path, text.as_bytes(), 0o644, 0o755)
            .map_err(|e| self.io(&e.message))
    }
}
