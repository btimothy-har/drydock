//! The login key pair of an app: an ed25519 pair that 1Password makes, in an SSH Key item of
//! drydock's vault. Its agent offers the key to the owner's ssh, and no private half passes through
//! drydock's hands to be written anywhere. drydock tags the item as its own, so that destroying the
//! server finds and deletes it. The record's entry holds the public half.
//!
//! drydock 0.7.0 and older kept the pair in a note, which no agent offers, and `op` cannot import
//! a key. So an update of the server gives such an app a new pair (`update.rs`); until then the
//! note's key is the app's.

use drydock_core::error::{Error, Result};
use drydock_core::types::{AppName, DeployKey, ServerName};

use super::Job;
use crate::engine::{Engine, Prepared};
use crate::op::server::login_key_title;
use crate::store::Write;

impl Engine<'_> {
    // The public half of the app's login key: the one its item holds, else that of a pair made
    // now. The vault is listed before anything is made, for `op` makes a second item of one title
    // and a rerun after a lost answer must find the first.
    pub(super) fn login_key(&self, job: &Job) -> Result<DeployKey> {
        let op = self.op_for_apps()?;
        let items = op.login_key_items(job.server, job.app)?;
        match items.ssh_key.or(items.note) {
            Some(id) => op.public_key_of(&id, &login_key_title(job.server, job.app)),
            None if items.foreign => Err(not_drydocks(job)),
            None => op.make_login_key(job.server, job.app),
        }
    }

    // The public half of the SSH Key item that takes the place of the app's old note, made when
    // there is none yet, put in the record too.
    pub(in crate::engine) fn replace_login_key(
        &self,
        held: &mut Prepared,
        server: &ServerName,
        app: &AppName,
    ) -> Result<()> {
        let op = self.op_for_apps()?;
        let key = match op.login_key_items(server, app)?.ssh_key {
            Some(id) => op.public_key_of(&id, &login_key_title(server, app))?,
            None => op.make_login_key(server, app)?,
        };
        let mut record = held.record.clone();
        if let Some(entry) = record.apps.get_mut(app) {
            entry.login_key = Some(key);
        }
        self.store.write(Write {
            server: server.clone(),
            record: record.clone(),
            state: None,
        })?;
        held.record = record;
        Ok(())
    }
}

// An item of the key's title that the owner made is neither used nor deleted: drydock's purge
// deletes only the items it tagged, so the app's key would outlive its removal.
pub(super) fn not_drydocks(job: &Job) -> Error {
    Error::failure(format!(
        "the item \"{}\" in 1Password is not drydock's: rename or delete it, then run this again",
        login_key_title(job.server, job.app)
    ))
}
