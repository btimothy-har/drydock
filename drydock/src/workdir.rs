//! Where drydock keeps what it needs on this machine while it works: one folder per user, the
//! lock that keeps two drydocks apart, the unpacked recipe and, for the length of one action, a
//! server's plain OpenTofu state.

use std::path::{Path, PathBuf};

use drydock_core::types::ServerName;

/// The folder drydock works in, `$XDG_STATE_HOME/drydock`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workdir {
    root: PathBuf,
}

impl Workdir {
    pub fn new(root: impl Into<PathBuf>) -> Workdir {
        Workdir { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The system lock, taken before the first read and held until the process ends.
    pub fn lock_path(&self) -> PathBuf {
        self.root.join("lock")
    }

    /// The only place a server's state file, OpenTofu's backup of it, its plan file and the
    /// record beside them may exist.
    pub fn server_dir(&self, server: &ServerName) -> PathBuf {
        self.root.join("servers").join(server.as_str())
    }

    /// Where the recipe whose files hash to `sha` is unpacked.
    pub fn recipe_dir(&self, sha: &str) -> PathBuf {
        self.root.join("recipe").join(sha)
    }
}
