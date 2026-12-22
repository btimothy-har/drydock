//! The apply that follows a change of a volume: it carries the volume in its request, and the
//! server mounts the disk or grows its filesystem.

use std::collections::BTreeMap;

use drydock_core::error::{Error, Result};
use drydock_core::types::{ServerName, VolumeName};

use super::{Engine, NO_SETTINGS, Want};
use crate::model::VolumeFile;
use crate::remote::Remote;
use crate::server_request::{request_of, storage_of};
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
        let (volume, mounted) = self.apply_with_volume(name, instance, notes)?;
        if mounted {
            return Ok(());
        }
        Err(Error::failure(format!(
            "{name} did not say volume {volume} is mounted: its answer has no storage-mount step"
        )))
    }

    /// The server's apply after the volume of the machine `instance` was made larger.
    pub fn grow_volume(
        &self,
        name: &ServerName,
        instance: &str,
        notes: &mut Vec<String>,
    ) -> Result<()> {
        self.apply_with_volume(name, instance, notes).map(drop)
    }

    // The volume's name, and whether the server's answer lists its mount.
    fn apply_with_volume(
        &self,
        name: &ServerName,
        instance: &str,
        notes: &mut Vec<String>,
    ) -> Result<(VolumeName, bool)> {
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
        let storage = storage_of(Some(instance), &volumes).ok_or_else(|| {
            Error::failure(format!("no volume is recorded as attached to {name}"))
        })?;
        let volume = storage.volume.clone();
        let request = request_of(name, &record, None, Some(storage));
        let host = format!("{name}.{}", settings.tailnet);
        let login = Login::start(
            self.runner,
            self.item.field("admin key")?,
            &host,
            record.host_key.as_ref(),
            self.app_window,
        )?;
        let outcome = Remote::new(&login).apply(&request)?;
        notes.extend(outcome.notes);
        if let Some(failure) = outcome.failed {
            return Err(Error::failure(failure.message));
        }
        let mounted = outcome
            .steps
            .iter()
            .any(|done| done.step.as_str() == "storage-mount");
        Ok((volume, mounted))
    }
}
