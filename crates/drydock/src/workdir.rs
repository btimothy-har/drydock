//! Where drydock keeps what it needs on this machine while it works: one folder per user, the
//! lock that keeps two drydocks apart, the unpacked recipes (a server's and a volume's) and, for
//! the length of one action, the plain OpenTofu state of a server or of a volume. Both the recipes
//! and the folders are handed out only against the lock, so nothing is unpacked or touched while
//! another drydock works.

use std::ffi::OsString;
use std::fs::{self, DirBuilder, File, Permissions, TryLockError};
use std::io::ErrorKind;
use std::marker::PhantomData;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use drydock_core::error::{Error, Result};
use drydock_core::files;
use drydock_core::types::{ServerName, VolumeName};
use serde::Serialize;

use crate::model::{RETIRED_LISTS, ServerFile, VolumeFile, pretty};
use crate::recipe::{self, RecipeHash};
use crate::store::{ServerRow, StateFile, Store, VolumeRow, VolumeWrite, Write};
use crate::tofu;

/// The system lock; the operating system lets it go when the process dies. It knows the folder
/// it was taken in, and no other folder accepts it.
#[derive(Debug)]
pub struct Lock {
    _file: File,
    root: PathBuf,
}

impl Lock {
    fn covers(&self, workdir: &Workdir) -> Result<()> {
        if self.root == workdir.root {
            return Ok(());
        }
        Err(Error::failure(format!(
            "the lock is of {}, not of {}: it keeps no drydock out of the folder it was asked to guard",
            self.root.display(),
            workdir.root.display()
        )))
    }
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

    /// The folder of this machine's user, from the real environment.
    pub fn from_environment() -> Result<Workdir> {
        Workdir::from_lookup(|name| std::env::var_os(name))
    }

    /// The folder `$XDG_STATE_HOME/drydock`, or `$HOME/.local/state/drydock` when that is not
    /// set. A value that is not an absolute path is ignored, as the XDG rule says: a relative
    /// folder would move with the working folder, and the lock with it.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<OsString>) -> Result<Workdir> {
        let absolute = |name| {
            lookup(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        let state = match (absolute("XDG_STATE_HOME"), absolute("HOME")) {
            (Some(state), _) => state,
            (None, Some(home)) => home.join(".local/state"),
            (None, None) => {
                return Err(Error::failure(
                    "drydock cannot tell where to keep its state: set XDG_STATE_HOME or HOME to an absolute path",
                ));
            }
        };
        Ok(Workdir::new(state.join("drydock")))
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
            Ok(()) => Ok(Lock {
                _file: file,
                root: self.root.clone(),
            }),
            Err(TryLockError::WouldBlock) => Err(Error::failure(
                "another drydock is working on this machine: wait for it to finish",
            )),
            Err(TryLockError::Error(e)) => Err(Error::failure(format!(
                "cannot lock {}: {e}",
                path.display()
            ))),
        }
    }

    /// The folder of a server's plain state, made for its owner alone, while `lock` is held. It is
    /// the only place a state file, OpenTofu's backup of it, its plan file and the record beside
    /// them may exist. `held` is the server's row in the store, which the folder's state is
    /// compared with when the folder ends.
    pub fn server<'l>(
        &self,
        lock: &'l Lock,
        server: &ServerName,
        held: Option<&ServerRow>,
    ) -> Result<ServerDir<'l>> {
        lock.covers(self)?;
        let servers = self.root.join("servers");
        let path = servers.join(server.as_str());
        private_folder(&servers)?;
        private_folder(&path)?;
        Ok(Dir::new(
            server.clone(),
            path,
            held.and_then(|row| row.state.clone()),
            lock,
        ))
    }

    /// The same for a volume, in `volumes/<name>`: the one place its state, its backup, the copy a
    /// refresh makes and its record may exist.
    pub fn volume<'l>(
        &self,
        lock: &'l Lock,
        volume: &VolumeName,
        held: Option<&VolumeRow>,
    ) -> Result<VolumeDir<'l>> {
        lock.covers(self)?;
        let volumes = self.root.join("volumes");
        let path = volumes.join(volume.as_str());
        private_folder(&volumes)?;
        private_folder(&path)?;
        Ok(Dir::new(
            volume.clone(),
            path,
            held.and_then(|row| row.state.clone()),
            lock,
        ))
    }

    /// Where the recipe whose files hash to `hash` is unpacked.
    pub fn recipe_dir(&self, hash: &RecipeHash) -> PathBuf {
        self.root.join("recipe").join(hash.as_str())
    }

    /// Writes the embedded server recipe to the folder of its hash and returns it. Every file is
    /// written again, so one changed or left half-done by an earlier run is restored.
    pub fn unpack_recipe(&self, lock: &Lock) -> Result<PathBuf> {
        self.unpack(lock, recipe::files())
    }

    /// The same for the volume's recipe, in the folder of its own hash.
    pub fn unpack_volume_recipe(&self, lock: &Lock) -> Result<PathBuf> {
        self.unpack(lock, recipe::volume_files())
    }

    fn unpack(&self, lock: &Lock, recipe_files: &[(&str, &[u8])]) -> Result<PathBuf> {
        lock.covers(self)?;
        let folder = self.recipe_dir(&RecipeHash::of(recipe_files));
        for (name, bytes) in recipe_files {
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
const STATE_BACKUP_FILE: &str = "terraform.tfstate.backup";
const RECORD_FILE: &str = "record.json";
const VAULT_FILE: &str = "vault";

/// What a refusal over a folder says to do: the folder is the person's to look at.
pub const ASIDE: &str = "move the folder aside, then run this again";

/// A server's folder in the state folder, or a volume's. What is in it is the recovery material of
/// a run that was killed: the folder goes when it holds no state, or exactly the state the store
/// holds, on whatever way it ends, and stays when it holds any other, one that cannot be read,
/// or while an OpenTofu run still holds it.
#[derive(Debug)]
pub struct Dir<'l, N, R> {
    name: N,
    path: PathBuf,
    /// The state the store holds for the server or volume, when the load gave it.
    stored: Option<StateFile>,
    /// Set by a refusal over what is in the folder: it is left exactly as it was.
    refused: bool,
    _lock: &'l Lock,
    record: PhantomData<R>,
}

pub type ServerDir<'l> = Dir<'l, ServerName, ServerFile>;
pub type VolumeDir<'l> = Dir<'l, VolumeName, VolumeFile>;

impl<'l, N, R> Dir<'l, N, R> {
    fn new(name: N, path: PathBuf, stored: Option<StateFile>, lock: &'l Lock) -> Self {
        Dir {
            name,
            path,
            stored,
            refused: false,
            _lock: lock,
            record: PhantomData,
        }
    }
}

impl<N, R> Dir<'_, N, R> {
    /// The folder itself, for what names it to a person.
    pub fn folder(&self) -> &Path {
        &self.path
    }

    /// Where OpenTofu keeps the state it reads and writes.
    pub fn state_path(&self) -> PathBuf {
        self.path.join(STATE_FILE)
    }

    /// Ties the folder to `vault_id`, the id of the vault whose run is working in it (a name is
    /// not unique across 1Password accounts). A state or record that a run of another vault left
    /// is refused: it would be stored in this vault's item, and that vault would lose its only
    /// copy. A folder with nothing in it takes the vault, and a folder without the mark (made by
    /// hand) is taken as this vault's.
    pub fn claim(&mut self, vault_id: &str) -> Result<()> {
        let marked = files::read_optional(&self.path.join(VAULT_FILE))?;
        let left = self.state_path().exists() || self.path.join(RECORD_FILE).exists();
        if let Some(other) = marked.as_deref().filter(|other| *other != vault_id)
            && left
        {
            self.refused = true;
            return Err(Error::failure(format!(
                "{} holds what a run under vault id {other} left, and this run is under vault id {vault_id}: {ASIDE}",
                self.path.display()
            )));
        }
        files::write_atomic(
            &self.path.join(VAULT_FILE),
            vault_id.as_bytes(),
            0o600,
            0o700,
        )
    }

    pub fn put_state(&self, state: &StateFile) -> Result<()> {
        files::write_atomic(&self.state_path(), state.bytes(), 0o600, 0o700)
    }

    pub fn state(&self) -> Result<Option<StateFile>> {
        files::read_optional(&self.state_path())?
            .map(|text| StateFile::parse(text.into_bytes()))
            .transpose()
    }

    /// The record the state does not hold (a server's region, size and image; a volume's kind and
    /// server), kept beside it so a rerun can write the store after a run that was killed between
    /// the apply and the write.
    pub fn put_record(&self, record: &R) -> Result<()>
    where
        R: Serialize,
    {
        let json = pretty(record);
        files::write_atomic(&self.path.join(RECORD_FILE), json.as_bytes(), 0o600, 0o700)
    }

    // The record a run left, as it is kept.
    fn read_record(&self) -> Result<Option<serde_json::Value>> {
        files::read_optional(&self.path.join(RECORD_FILE))?
            .map(|json| Ok(serde_json::from_str(&json)?))
            .transpose()
    }
}

impl ServerDir<'_> {
    /// The record a run left. A server's lists are kept on the server, never in its record: lists
    /// a record holds are dropped as it is read.
    pub fn record(&self) -> Result<Option<ServerFile>> {
        self.read_record()?
            .map(|mut record| {
                if let Some(fields) = record.as_object_mut() {
                    for retired in RETIRED_LISTS {
                        fields.remove(retired);
                    }
                }
                Ok(serde_json::from_value(record)?)
            })
            .transpose()
    }

    /// Writes to the store and then ends the folder by the same rule as a drop, so it goes only
    /// when the store holds the state in it. A write for another server is refused: it would
    /// clear the recovery material of this one.
    pub fn write_through(mut self, store: &dyn Store, write: Write) -> Result<()> {
        if write.server != self.name {
            return Err(Error::failure(format!(
                "the write is for {}, not for {}: its folder is left as it is",
                write.server, self.name
            )));
        }
        let written = write.state.clone();
        store.write(write)?;
        if written.is_some() {
            self.stored = written;
        }
        self.end()
    }
}

impl VolumeDir<'_> {
    /// The record a run left.
    pub fn record(&self) -> Result<Option<VolumeFile>> {
        self.read_record()?
            .map(|record| Ok(serde_json::from_value(record)?))
            .transpose()
    }

    /// `write_through` for a volume.
    pub fn write_through(mut self, store: &dyn Store, write: VolumeWrite) -> Result<()> {
        if write.volume != self.name {
            return Err(Error::failure(format!(
                "the write is for {}, not for {}: its folder is left as it is",
                write.volume, self.name
            )));
        }
        let written = write.state.clone();
        store.write_volume(write)?;
        if written.is_some() {
            self.stored = written;
        }
        self.end()
    }

    /// Takes the state a refresh wrote to `copy` as the folder's state, when it still holds the
    /// volume. A copy that does not (Vultr no longer lists the volume) is deleted, the folder's
    /// state is left as it is, and the answer is `None`: moving it over the state would leave a
    /// state without the volume, from which a later apply would make a new, empty one. A copy
    /// with the folder state's serial changed nothing OpenTofu counts, and the folder's state is
    /// kept: two different states of one serial are refused by the next run's settle.
    pub fn take_refreshed(&self, copy: &Path) -> Result<Option<StateFile>> {
        let read = fs::read(copy)
            .map_err(|e| Error::failure(format!("cannot read {}: {e}", copy.display())))?;
        let refreshed = StateFile::parse(read)?;
        let kept = self.state()?;
        self.gone(fs::remove_file(copy))?;
        if !refreshed.holds_the_volume() {
            return Ok(None);
        }
        match kept.filter(|kept| kept.serial() == refreshed.serial()) {
            Some(kept) => Ok(Some(kept)),
            None => {
                self.put_state(&refreshed)?;
                Ok(Some(refreshed))
            }
        }
    }
}

impl<N, R> Dir<'_, N, R> {
    /// Ends the folder as it is ended when the value is dropped, and says when that fails.
    pub fn release(self) -> Result<()> {
        self.end()
    }

    fn end(&self) -> Result<()> {
        if self.refused || tofu::still_running(&self.state_path()) {
            return Ok(());
        }
        match self.state() {
            Ok(Some(state))
                if self.stored.as_ref().map(StateFile::bytes) != Some(state.bytes()) =>
            {
                Ok(())
            }
            Err(_) => Ok(()),
            Ok(_) => self.remove(),
        }
    }

    /// Removes the state, its backup and the copy a refresh wrote, and nothing else: the folder
    /// keeps its vault's mark.
    pub fn remove_state(&self) -> Result<()> {
        for file in [STATE_FILE, STATE_BACKUP_FILE] {
            self.gone(fs::remove_file(self.path.join(file)))?;
        }
        self.gone(fs::remove_file(tofu::refreshed_copy(&self.state_path())))
    }

    /// Removes the folder with everything in it whatever it holds: after the store forgot the
    /// server or volume, whose last state is rightly newer than the row that is gone.
    pub fn clear(self) -> Result<()> {
        self.remove()
    }

    // The state, its backup and the refresh copy go before the rest, so a removal that is cut short never leaves
    // a state whose record is already gone.
    fn remove(&self) -> Result<()> {
        self.remove_state()?;
        self.gone(fs::remove_dir_all(&self.path))
    }

    fn gone(&self, removed: std::io::Result<()>) -> Result<()> {
        match removed {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(Error::failure(format!(
                "cannot remove {}: {e}",
                self.path.display()
            ))),
            _ => Ok(()),
        }
    }
}

impl<N, R> Drop for Dir<'_, N, R> {
    // A `?` or a panic anywhere after the state was put in the folder ends here.
    fn drop(&mut self) {
        let _ = self.end();
    }
}
