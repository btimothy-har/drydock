//! The apply that follows a change of a volume: it carries the volume in its request, and the
//! server mounts the disk or grows its filesystem.

use std::collections::BTreeMap;

use drydock_core::error::{Error, Result};
use drydock_core::request::{Outcome, Request};
use drydock_core::types::{ServerName, VolumeName};

use super::secrets::{holds_an_environment, lacks_a_token};
use super::{Engine, NO_SETTINGS, Want};
use crate::model::VolumeFile;
use crate::remote::Remote;
use crate::server_request::{on_machine, request_of};
use crate::ssh::Login;

impl Engine<'_> {
    /// The server's apply after a volume was attached to the machine `instance` of server `name`:
    /// the server mounts it, formatting a disk that shows no data at all first. It is an error
    /// unless the server's answer shows the mount. The notes the server made are added to
    /// `notes`. The store is read here, for the volume's item was written just before.
    pub fn mount_volume(
        &self,
        name: &ServerName,
        instance: &str,
        notes: &mut Vec<String>,
    ) -> Result<()> {
        self.apply_with_volume(name, instance, notes, "storage-mount", "mounted")
    }

    /// The server's apply after the volume of the machine `instance` was made larger: it is an
    /// error unless the server's answer shows the filesystem grown or found as large.
    pub fn grow_volume(
        &self,
        name: &ServerName,
        instance: &str,
        notes: &mut Vec<String>,
    ) -> Result<()> {
        self.apply_with_volume(name, instance, notes, "storage-grow", "grown")
    }

    /// The server's apply of all it should hold. The kept tokens of the apps' Environments go with
    /// it only when the server says that it lacks one.
    pub(super) fn apply_whole(
        &self,
        remote: &Remote,
        name: &ServerName,
        request: &mut Request,
    ) -> Result<Outcome> {
        if holds_an_environment(request) && lacks_a_token(request, &remote.plan(request)?) {
            self.add_kept_tokens(name, request)?;
        }
        remote.apply(request)
    }

    // The server's apply with the volume of `instance`, which fails unless its answer lists
    // the step `done`.
    fn apply_with_volume(
        &self,
        name: &ServerName,
        instance: &str,
        notes: &mut Vec<String>,
        done: &str,
        said: &str,
    ) -> Result<()> {
        let mut snapshot = self.store.load(&Want::default())?;
        let settings = snapshot
            .settings
            .ok_or_else(|| Error::failure(NO_SETTINGS))?;
        let record = snapshot
            .servers
            .remove(name)
            .ok_or_else(|| Error::failure(format!("{name} is not a server drydock holds")))?
            .record;
        let volumes: BTreeMap<VolumeName, VolumeFile> = snapshot
            .volumes
            .into_iter()
            .map(|(volume, row)| (volume, row.record))
            .collect();
        let storage = on_machine(Some(instance), &volumes, record.volume.as_ref())?
            .ok_or_else(|| Error::failure(format!("no volume is recorded as attached to {name}")))?
            .data;
        let volume = storage.volume.clone();
        let mut request = request_of(&record, Some(storage));
        let host = format!("{name}.{}", settings.tailnet);
        let login = Login::start(
            self.runner,
            self.item.field("admin key")?,
            &host,
            record.host_key.as_ref(),
            self.app_window,
        )?;
        let remote = Remote::new(&login);
        let outcome = self.apply_whole(&remote, name, &mut request)?;
        notes.extend(outcome.notes);
        if let Some(failure) = outcome.failed {
            return Err(Error::failure(failure.message));
        }
        if outcome.steps.iter().any(|s| s.step.as_str() == done) {
            return Ok(());
        }
        Err(Error::failure(format!(
            "{name} did not say volume {volume} is {said}: its answer has no {done} step"
        )))
    }
}
