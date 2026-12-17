//! Where drydock keeps what it needs on this machine while it works: one folder per user, the
//! lock that keeps two drydocks apart, the unpacked recipe and, for the length of one action, a
//! server's plain OpenTofu state.

use std::fs::{self, DirBuilder, File, Permissions, TryLockError};
use std::io::ErrorKind;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use drydock_core::error::{Error, Result};
use drydock_core::files;
use drydock_core::types::ServerName;

use crate::model::ServerFile;
use crate::recipe::{self, RecipeHash};
use crate::store::{StateFile, Store, Write};

/// The system lock; the operating system lets it go when the process dies.
#[derive(Debug)]
pub struct Lock {
    _file: File,
}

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

    /// Takes the system lock, which is held until the returned value is dropped or the process
    /// ends. It never waits: another drydock holding it is an error. The state folder is made
    /// for its owner alone.
    pub fn lock(&self) -> Result<Lock> {
        private_folder(&self.root)?;
        let path = self.root.join("lock");
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| Error::failure(format!("cannot open {}: {e}", path.display())))?;
        match file.try_lock() {
            Ok(()) => Ok(Lock { _file: file }),
            Err(TryLockError::WouldBlock) => Err(Error::failure(
                "another drydock is working on this machine: wait for it to finish",
            )),
            Err(TryLockError::Error(e)) => Err(Error::failure(format!(
                "cannot lock {}: {e}",
                path.display()
            ))),
        }
    }

    /// The folder of a server's plain state, made for its owner alone. It is the only place a
    /// state file, OpenTofu's backup of it, its plan file and the record beside them may exist.
    pub fn server(&self, server: &ServerName) -> Result<ServerDir> {
        let servers = self.root.join("servers");
        let path = servers.join(server.as_str());
        private_folder(&servers)?;
        private_folder(&path)?;
        Ok(ServerDir {
            server: server.clone(),
            path,
        })
    }

    /// Where the recipe whose files hash to `hash` is unpacked.
    pub fn recipe_dir(&self, hash: &RecipeHash) -> PathBuf {
        self.root.join("recipe").join(hash.as_str())
    }

    /// Writes the embedded recipe to the folder of its hash and returns it. Every file is
    /// written again, so one changed or left half-done by an earlier run is restored.
    pub fn unpack_recipe(&self) -> Result<PathBuf> {
        let folder = self.recipe_dir(&recipe::hash());
        for (name, bytes) in recipe::files() {
            files::write_atomic(&folder.join(name), bytes, 0o600, 0o700)?;
        }
        Ok(folder)
    }
}

/// Makes `path` for its owner alone, and makes it so when it already exists with wider modes.
/// A link is refused: the state would go where it points, and clearing the folder would leave
/// it there.
fn private_folder(path: &Path) -> Result<()> {
    let fail = |e: std::io::Error| Error::failure(format!("cannot make {}: {e}", path.display()));
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(fail)?;
    if !fs::symlink_metadata(path).map_err(fail)?.is_dir() {
        return Err(Error::failure(format!(
            "{} is a link, not a folder: the plain state must not leave the state folder",
            path.display()
        )));
    }
    fs::set_permissions(path, Permissions::from_mode(0o700)).map_err(fail)
}

const STATE_FILE: &str = "terraform.tfstate";
const RECORD_FILE: &str = "record.json";

/// A server's folder in the state folder. What is in it is the recovery material of a run
/// that was killed: the folder goes once the store holds the state, or when a plan ends.
#[derive(Debug)]
pub struct ServerDir {
    server: ServerName,
    path: PathBuf,
}

impl ServerDir {
    /// Where OpenTofu keeps the state it reads and writes.
    pub fn state_path(&self) -> PathBuf {
        self.path.join(STATE_FILE)
    }

    pub fn put_state(&self, state: &StateFile) -> Result<()> {
        files::write_atomic(&self.state_path(), state.bytes(), 0o600, 0o700)
    }

    pub fn state(&self) -> Result<Option<StateFile>> {
        files::read_optional(&self.state_path())?
            .map(|text| StateFile::parse(text.into_bytes()))
            .transpose()
    }

    /// The record the state does not hold (region, size, image), kept beside it so a rerun can
    /// write the store after a run that was killed between the apply and the write.
    pub fn put_record(&self, record: &ServerFile) -> Result<()> {
        let json = record.to_json();
        files::write_atomic(&self.path.join(RECORD_FILE), json.as_bytes(), 0o600, 0o700)
    }

    pub fn record(&self) -> Result<Option<ServerFile>> {
        files::read_optional(&self.path.join(RECORD_FILE))?
            .map(|json| ServerFile::parse(&json))
            .transpose()
    }

    /// Writes to the store and, only when it holds the write, removes the folder. A write for
    /// another server is refused: it would clear the recovery material of this one.
    pub fn write_through(self, store: &dyn Store, write: Write) -> Result<()> {
        if write.server != self.server {
            return Err(Error::failure(format!(
                "the write is for {}, not for {}: its folder is left as it is",
                write.server, self.server
            )));
        }
        store.write(write)?;
        self.clear()
    }

    /// Removes the folder with everything in it: at the end of a plan, or of a run that
    /// wrote nothing.
    pub fn clear(self) -> Result<()> {
        match fs::remove_dir_all(&self.path) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(Error::failure(format!(
                "cannot remove {}: {e}",
                self.path.display()
            ))),
            _ => Ok(()),
        }
    }
}
