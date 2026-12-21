//! 1Password's SSH agent file: it offers to `ssh` only the keys of the vaults the file lists,
//! so a Mac whose file lacks the vault drydock cannot log in to a server with the admin key.
//! `HOME` is always a parameter, so a test never touches the real file.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use drydock_core::error::{Error, Result};

const FILE: &str = ".config/1Password/ssh/agent.toml";
const PRIVATE: &str = "[[ssh-keys]]\nvault = \"Private\"\n";

/// What to put in the file so that it offers the vault drydock keeps its keys in.
#[derive(Debug, PartialEq, Eq)]
pub struct Change {
    pub path: PathBuf,
    pub vault: String,
    /// The whole file when `creates`, else the lines added at its end.
    pub text: String,
    pub creates: bool,
}

/// Whether some line of `text` reads `vault = "<vault>"`, apart from comments and other vaults.
pub fn has_vault(text: &str, vault: &str) -> bool {
    let quoted = format!("\"{vault}\"");
    text.lines().any(|line| {
        line.trim()
            .strip_prefix("vault")
            .and_then(|rest| rest.trim_start().strip_prefix('='))
            .is_some_and(|rest| rest.trim_start() == quoted)
    })
}

/// What the file under `home` needs, or `None` when it offers the vault already. A file that
/// cannot be read as text is an error: it is never written over.
pub fn pending(home: &Path, vault: &str) -> Result<Option<Change>> {
    let path = home.join(FILE);
    let entry = format!("[[ssh-keys]]\nvault = \"{vault}\"\n");
    let (text, creates) = match fs::read_to_string(&path) {
        Ok(existing) if has_vault(&existing, vault) => return Ok(None),
        Ok(existing) if existing.is_empty() => (format!("{PRIVATE}\n{entry}"), false),
        Ok(existing) if existing.ends_with('\n') => (format!("\n{entry}"), false),
        Ok(_) => (format!("\n\n{entry}"), false),
        Err(error) if error.kind() == ErrorKind::NotFound => (format!("{PRIVATE}\n{entry}"), true),
        Err(error) => return Err(Error::failure(error.to_string())),
    };
    Ok(Some(Change {
        path,
        vault: vault.to_owned(),
        text,
        creates,
    }))
}

impl Change {
    /// Makes the file, and the folders above it that are missing (0700; the file 0600), or adds
    /// the lines at its end: nothing before them is rewritten.
    pub fn write(&self) -> Result<()> {
        let failed = |error: std::io::Error| Error::failure(error.to_string());
        let mut options = OpenOptions::new();
        if self.creates {
            if let Some(folder) = self.path.parent() {
                DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(folder)
                    .map_err(failed)?;
            }
            options.create_new(true).write(true).mode(0o600);
        } else {
            options.append(true);
        }
        let mut file = options.open(&self.path).map_err(|error| {
            // `create_new` refuses a link even when it points at nothing.
            if error.kind() == ErrorKind::AlreadyExists && self.path.is_symlink() {
                Error::failure(
                    "it is a link to a file that is not there: make that file or remove the link, \
                     then run drydock again",
                )
            } else {
                failed(error)
            }
        })?;
        file.write_all(self.text.as_bytes()).map_err(failed)
    }
}
