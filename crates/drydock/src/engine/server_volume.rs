//! What a server's destroy does with the volume its machine holds: the release on the server
//! before the machine goes (best effort, as the tunnel connector's stop), then, after the machine
//! rows, the wait for Vultr to free it and its record, and for a purge its removal.

use std::cell::Cell;
use std::collections::BTreeMap;

use drydock_core::error::{Error, Result};
use drydock_core::types::{NonEmpty, ServerName, VolumeName};

use super::event::{Ending, Event};
use super::plan::{Account, Step, VOLUME, Verb};
use super::volume::VolumeAction;
use super::{Action, Engine, Prepared};
use crate::model::{SeenVolume, ServerFile, VolumeFile};
use crate::remote::Remote;
use crate::ssh::Login;
use crate::store::{StateFile, VolumeRow};
use crate::tofu::volume::kind_word;
use crate::workdir::Lock;

/// The volume bound to the server's machine.
pub(super) struct ServerVolume {
    name: VolumeName,
    record: VolumeFile,
    // A second volume seen on the machine: a destroy is refused, for a server holds one.
    also: Option<VolumeName>,
    // The machine went in an earlier run of the destroy, and the item still names the server.
    gone: bool,
    // The release on the server stopped the apps and unmounted the volume.
    released: Cell<bool>,
}

impl ServerVolume {
    fn described(&self) -> String {
        let (size, kind) = (self.record.size_gb, kind_word(self.record.kind));
        format!("{} ({size} GB, {kind})", self.name)
    }
}

fn volume_step(account: Account, verb: Verb, what: String) -> Step {
    Step {
        account,
        verb,
        target: format!("{VOLUME}{what}"),
        undo: None,
        footnote: None,
    }
}

impl Engine<'_> {
    /// The volume on the machine of `state`, decided on the instance's id as each volume's item
    /// or its folder's newer state shows it, and kept in `record` as the volume this destroy saw.
    /// A state with no instance (the machine went in an earlier run, or its apply was cut once
    /// the outputs were gone) binds the volume `record` saw, for its wait and record alone, while
    /// its item has not been put on another instance since.
    pub(super) fn held_volume(
        &self,
        lock: &Lock,
        volumes: &BTreeMap<VolumeName, VolumeRow>,
        state: Option<&StateFile>,
        record: &mut ServerFile,
    ) -> Result<Option<ServerVolume>> {
        let bound = |name: &VolumeName, also, gone| ServerVolume {
            name: name.clone(),
            record: volumes[name].record.clone(),
            also,
            gone,
            released: Cell::new(false),
        };
        let Some(instance) = state.and_then(|s| s.output("instance_id")) else {
            let seen = record.volume.as_ref().filter(|seen| {
                volumes.get(&seen.name).is_some_and(|v| {
                    v.record
                        .instance
                        .as_ref()
                        .is_none_or(|i| *i == seen.instance)
                })
            });
            return Ok(seen.map(|seen| bound(&seen.name, None, true)));
        };
        let mut on = self.volumes_on(lock, volumes, instance)?.into_iter();
        let held = on.next().map(|name| bound(&name, on.next(), false));
        record.volume = match &held {
            Some(volume) => Some(SeenVolume {
                name: volume.name.clone(),
                instance: NonEmpty::try_from(instance.to_owned()).map_err(Error::failure)?,
            }),
            None => None,
        };
        Ok(held)
    }

    /// A destroy's rows for its volume: the release, before every other row, and the rows after
    /// the machine's, before the server's forget row. Once the machine is gone only the wait and
    /// the record are left: a purge follows only the volume this run saw on the machine.
    pub(super) fn volume_rows(
        &self,
        lock: &Lock,
        p: &Prepared,
        action: &Action,
    ) -> Result<(Option<Step>, Vec<Step>)> {
        let (
            Action::Destroy {
                name: server,
                purge,
            },
            Some(volume),
        ) = (action, &p.volume)
        else {
            return Ok((None, Vec::new()));
        };
        let name = &volume.name;
        if let Some(other) = &volume.also {
            return Err(Error::failure(format!(
                "volumes {name} and {other} are both on the machine of {server}: a server holds one volume; storage list shows them"
            )));
        }
        let free = VolumeAction::Free { name: name.clone() };
        let mut after = self.volume_plan_under(lock, &free)?.steps;
        if volume.gone {
            return Ok((None, after));
        }
        if *purge {
            after.push(volume_step(
                Account::Vultr,
                Verb::Remove,
                volume.described(),
            ));
            after.push(volume_step(
                Account::OnePassword,
                Verb::Remove,
                name.to_string(),
            ));
        }
        Ok((Some(Step::release(name)), after))
    }

    // What a purge says when the volume's machine went in an earlier run: this run waited for the
    // volume and recorded it, and deleted nothing.
    fn unpurged(volume: &ServerVolume, action: &Action) -> Option<String> {
        let name = &volume.name;
        (volume.gone && matches!(action, Action::Destroy { purge: true, .. })).then(|| format!(
            "volume {name} was not deleted: the machine it was on went in an earlier run, so this run only freed it; storage destroy {name} removes it"
        ))
    }

    /// A machine row refused after the release left the machine as it was, with its apps
    /// stopped: the refusal says so.
    pub(super) fn after_release(&self, p: &Prepared, e: Error) -> Error {
        match &p.volume {
            Some(volume) if volume.released.get() => Error::failure(format!(
                "{}; the apps stay stopped and /data unmounted until the next apply",
                e.message
            )),
            _ => e,
        }
    }

    /// Stops the apps and unmounts the volume over the admin login, within `connector_window`. It
    /// never fails the destroy: the person typed the server's name, so a failure is a note.
    pub(super) fn release_volume(&self, p: &Prepared, name: &ServerName) -> Option<String> {
        let volume = p.volume.as_ref()?;
        let Err(why) = self.try_release(p, name) else {
            volume.released.set(true);
            return None;
        };
        Some(format!(
            "volume {} was not unmounted ({}): its filesystem is as after a power cut and is replayed when it is next mounted",
            volume.name, why.message
        ))
    }

    fn try_release(&self, p: &Prepared, name: &ServerName) -> Result<String> {
        let host = format!("{name}.{}", p.settings.tailnet);
        let login = Login::start(
            self.runner,
            self.item.field("admin key")?,
            &host,
            p.record.host_key.as_ref(),
            self.connector_window,
        )
        .map_err(|_| Error::failure("the server did not answer"))?;
        Remote::new(&login).release_storage_held(self.connector_window)
    }

    /// Runs the volume's rows that start at `first` up to the first that ends in 1Password: the
    /// wait and its record, or a purge's removal, whose own plan read refuses a volume attached
    /// since. Says how the rows ended and how many it took: a wait that finds Vultr no longer
    /// lists the volume takes the purge's rows too, with nothing left to delete at Vultr.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn volume_group(
        &self,
        lock: &Lock,
        p: &Prepared,
        action: &Action,
        rows: &[Step],
        first: usize,
        notes: &mut Vec<String>,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> (Ending, usize) {
        let volume = p
            .volume
            .as_ref()
            .expect("a volume row comes with the server's volume");
        let name = volume.name.clone();
        let group = |rows: &[Step]| {
            rows.iter()
                .position(|s| s.account == Account::OnePassword && !s.is_left_behind())
                .map_or(rows.len(), |last| last + 1)
        };
        let n = group(rows);
        let purge = rows[..n].iter().any(|s| s.deletes_a_volume().is_some());
        let purged = rows.get(n).is_some_and(|s| s.deletes_a_volume().is_some());
        let own = if purge {
            VolumeAction::Destroy { name }
        } else {
            VolumeAction::Free { name }
        };
        let (ending, lost) = match self.volume_steps(lock, &own, &rows[..n], first, emit, stop) {
            Ok(ran) => ran,
            Err(e) => {
                emit(Event::StepStarted { step: first });
                emit(Event::StepFailed {
                    step: first,
                    message: e.message,
                });
                (Ending::Failed, false)
            }
        };
        let (described, name) = (volume.described(), &volume.name);
        if lost {
            notes.push(format!(
                "Vultr no longer has volume {name}: its item in 1Password is stale, and was left as it was"
            ));
            let n = if purged { n + group(&rows[n..]) } else { n };
            return (ending, n);
        }
        match ending {
            Ending::Done if purge => notes.push(format!(
                "Deleted: volume {described} and all data on it. This cannot be undone."
            )),
            Ending::Done if !purged => {
                notes.push(format!(
                    "Kept: volume {described}, now free. storage attach puts it on another server; storage destroy removes it."
                ));
                notes.extend(Self::unpurged(volume, action));
            }
            Ending::Done => {}
            _ if purge => notes.push(format!(
                "volume {name} was not deleted, or only at Vultr: storage destroy {name} finishes it"
            )),
            _ if purged => notes.push(format!(
                "volume {name} was not deleted: storage destroy {name} removes it once Vultr shows it free"
            )),
            _ => {}
        }
        (ending, n)
    }
}
