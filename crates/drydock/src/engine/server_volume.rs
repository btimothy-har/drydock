//! What a server's destroy or replace does with the volume its machine holds: the release on the
//! server before the machine goes (best effort, as the tunnel connector's stop), then, right after
//! the machine rows, the wait for Vultr to free it and its record; a destroy's purge then removes
//! it, a replace attaches it to the new machine, and the server mounts it after its install.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use drydock_core::error::{Error, Result};
use drydock_core::types::{NonEmpty, ServerName, VolumeName};

use super::event::{Ending, Event};
use super::plan::{Account, Step, VOLUME, Verb};
use super::volume::VolumeAction;
use super::{Action, Engine, Prepared, Want};
use crate::model::{SeenVolume, ServerFile, VolumeFile};
use crate::remote::Remote;
use crate::ssh::Login;
use crate::store::{StateFile, VolumeRow};
use crate::tofu::volume::kind_word;
use crate::workdir::Lock;

/// The volume bound to the server's machine.
pub(super) struct ServerVolume {
    pub(super) name: VolumeName,
    server: ServerName,
    record: VolumeFile,
    // The machine's instance it was seen on; none once the machine is gone.
    machine: Option<String>,
    // A second volume seen on the machine: a destroy is refused, for a server holds one.
    also: Option<VolumeName>,
    // The item still names the server, but the volume is not on its machine: the machine went
    // in an earlier run of a destroy, or an earlier replace did not attach it to the new one.
    pub(super) gone: bool,
    // The release on the server stopped the apps and unmounted the volume.
    released: Cell<bool>,
    // A wait found that Vultr no longer lists the volume: the rows after it have nothing to do.
    lost: Cell<bool>,
}

impl ServerVolume {
    fn described(&self) -> String {
        let (size, kind) = (self.record.size_gb, kind_word(self.record.kind));
        format!("{} ({size} GB, {kind})", self.name)
    }
}

/// A server action's rows for its volume: before every other row, right after the machine's,
/// and before the server's last row.
pub(super) struct VolumeRows {
    pub before: Vec<Step>,
    pub after_machine: Vec<Step>,
    pub last: Vec<Step>,
}

fn volume_step(account: Account, verb: Verb, what: String) -> Step {
    Step {
        account,
        verb,
        target: format!("{VOLUME}{what}"),
        undo: None,
        server: None,
        footnote: None,
    }
}

/// The rows that attach volume `name` to `server`'s machine and record it, worded as `storage
/// attach` words them, for the attach runs as that action.
pub(super) fn attach_rows(name: &VolumeName, server: &ServerName) -> [Step; 2] {
    [
        volume_step(
            Account::Vultr,
            Verb::Change,
            format!("{name} (attach to {server})"),
        ),
        volume_step(Account::OnePassword, Verb::Record, name.to_string()),
    ]
}

impl Engine<'_> {
    /// The volume of a destroy or a `server new`: the one on the machine of `state`, decided on
    /// the instance's id as each volume's item or its folder's newer state shows it, and kept in
    /// `record` as the volume this server was seen with. With none on the machine, the volume
    /// `record` saw is bound as gone while its item is free or still on the instance it was seen
    /// on: by a destroy whose state has no instance (the machine went in an earlier run, or its
    /// apply was cut once the outputs were gone), for its wait and record alone; by a `server
    /// new`, to be told of.
    pub(super) fn held_volume(
        &self,
        lock: &Lock,
        volumes: &BTreeMap<VolumeName, VolumeRow>,
        state: Option<&StateFile>,
        record: &mut ServerFile,
        action: &Action,
    ) -> Result<Option<ServerVolume>> {
        let server = action.name();
        let new = match action {
            Action::Destroy { .. } => false,
            Action::New { .. } => true,
            _ => return Ok(None),
        };
        let bound = |name: &VolumeName, machine: Option<&str>, also, gone| ServerVolume {
            name: name.clone(),
            server: server.clone(),
            record: volumes[name].record.clone(),
            machine: machine.map(str::to_owned),
            also,
            gone,
            released: Cell::new(false),
            lost: Cell::new(false),
        };
        let instance = state.and_then(|s| s.output("instance_id"));
        if let Some(instance) = instance {
            let mut on = self.volumes_on(lock, volumes, instance)?.into_iter();
            if let Some(name) = on.next() {
                record.volume = Some(SeenVolume {
                    name: name.clone(),
                    instance: NonEmpty::try_from(instance.to_owned()).map_err(Error::failure)?,
                });
                return Ok(Some(bound(&name, Some(instance), on.next(), false)));
            }
        }
        let seen = record.volume.as_ref().filter(|seen| {
            (new || instance.is_none())
                && volumes.get(&seen.name).is_some_and(|v| {
                    v.record
                        .instance
                        .as_ref()
                        .is_none_or(|i| *i == seen.instance)
                })
        });
        let held = seen.map(|seen| bound(&seen.name, None, None, true));
        if held.is_none() {
            record.volume = None;
        }
        Ok(held)
    }

    /// The rows of the volume a destroy or a replace keeps. A destroy releases it, waits for it
    /// free and records it after the machine rows, and with a purge removes it; once the machine
    /// is gone only the wait and the record are left. A replace releases it, waits for it free,
    /// attaches it to the new machine and records it right after the machine row, so a failed
    /// join, login or install leaves it attached; the server mounts it after its install, on
    /// every `server new` that finds it on the machine.
    pub(super) fn volume_rows(
        &self,
        lock: &Lock,
        p: &Prepared,
        action: &Action,
        replaces: bool,
    ) -> Result<VolumeRows> {
        let mut rows = VolumeRows {
            before: Vec::new(),
            after_machine: Vec::new(),
            last: Vec::new(),
        };
        let Some(volume) = &p.volume else {
            return Ok(rows);
        };
        let (name, server) = (&volume.name, &volume.server);
        let free = |then| VolumeAction::Free {
            name: name.clone(),
            then,
        };
        match action {
            Action::Destroy { purge, .. } => {
                if let Some(other) = &volume.also {
                    return Err(Error::failure(format!(
                        "volumes {name} and {other} are both on the machine of {server}: a server holds one volume; storage list shows them"
                    )));
                }
                rows.last = self.volume_plan_under(lock, &free(None))?.steps;
                if volume.gone {
                    return Ok(rows);
                }
                rows.before.push(Step::release(name));
                if *purge {
                    let removal = volume_step(Account::Vultr, Verb::Remove, volume.described());
                    rows.last.push(removal);
                    let forget = volume_step(Account::OnePassword, Verb::Remove, name.to_string());
                    rows.last.push(forget);
                }
            }
            _ if volume.gone => {}
            _ if replaces => {
                rows.before.push(Step::release(name));
                rows.after_machine = self
                    .volume_plan_under(lock, &free(Some(server.clone())))?
                    .steps;
                rows.after_machine.extend(attach_rows(name, server));
                rows.last.push(Step::mount(name));
            }
            _ => rows.last.push(Step::mount(name)),
        }
        Ok(rows)
    }

    /// What a `server new` says of the volume it bound as gone: an earlier replace left it off
    /// the machine.
    pub(super) fn volume_note(&self, p: &Prepared, action: &Action) -> Option<String> {
        let volume = p.volume.as_ref().filter(|v| v.gone)?;
        let (name, server) = (&volume.name, &volume.server);
        matches!(action, Action::New { .. }).then(|| format!(
            "volume {name} was on an earlier machine of {server} and is not attached to this one: storage attach {name} {server} puts it back"
        ))
    }

    /// A machine row refused after the release: while the stored state still shows the machine
    /// the volume was on, the machine is as it was, with its apps stopped; a replace that already
    /// took the old machine says how to get the volume back.
    pub(super) fn after_release(&self, p: &Prepared, action: &Action, e: Error) -> Error {
        let Some(volume) = p.volume.as_ref().filter(|v| v.released.get()) else {
            return e;
        };
        let (name, server) = (&volume.name, &volume.server);
        match self.stored_instance(server) {
            Ok(now) if now == volume.machine => Error::failure(format!(
                "{}; the apps stay stopped and /data unmounted until the next apply",
                e.message
            )),
            Ok(_) if matches!(action, Action::New { .. }) => Error::failure(format!(
                "{}; the old machine is gone: once {server} is up, storage attach {name} {server} puts the volume on it",
                e.message
            )),
            _ => e,
        }
    }

    /// Stops the apps and unmounts the volume over the admin login, within `connector_window`. It
    /// never fails the run: the person typed the server's name, so a failure is a note.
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

    /// Runs the volume's rows that start at `first` up to the first that ends in 1Password, as
    /// the volume action their first row is: the wait and its record, a replace's attach, or a
    /// purge's removal, whose own plan read refuses a volume attached since. Says how the rows
    /// ended and how many it took: a wait that finds Vultr no longer lists the volume takes the
    /// purge's or the attach's rows too, with nothing left to do at Vultr.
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
        let (name, server) = (volume.name.clone(), volume.server.clone());
        let group = |rows: &[Step]| {
            rows.iter()
                .position(|s| s.account == Account::OnePassword && !s.is_left_behind())
                .map_or(rows.len(), |last| last + 1)
        };
        let n = group(rows);
        let next = rows.get(n);
        let purged = next.is_some_and(|s| s.deletes_a_volume().is_some());
        let attached = next.is_some_and(|s| s.verb == Verb::Change);
        let own = match rows[..n]
            .iter()
            .find(|s| !s.is_left_behind())
            .map(|s| s.verb)
        {
            Some(Verb::Remove) => VolumeAction::Destroy { name },
            Some(Verb::Change) => VolumeAction::Attach { name, server },
            _ => VolumeAction::Free {
                name,
                then: attached.then_some(server),
            },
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
        let (described, name, server) = (volume.described(), &volume.name, &volume.server);
        if lost {
            volume.lost.set(true);
            notes.push(format!(
                "Vultr no longer has volume {name}: its item in 1Password is stale, and was left as it was"
            ));
            if ending != Ending::Done || !(purged || attached) {
                return (ending, n);
            }
            // The rows that follow have nothing to do: an attach's are done, and a purge's are
            // left without a mark, for its item stays.
            let more = group(&rows[n..]);
            if attached {
                for step in first + n..first + n + more {
                    emit(Event::StepStarted { step });
                    emit(Event::StepDone { step });
                }
            }
            return (ending, n + more);
        }
        // The purge or the attach that follows the wait runs on in the same call, so a stop
        // answered before it still says what is left to do.
        if ending == Ending::Done && (purged || attached) {
            let (ending, more) =
                self.volume_group(lock, p, action, &rows[n..], first + n, notes, emit, stop);
            return (ending, n + more);
        }
        let note = match (&own, ending) {
            (VolumeAction::Destroy { .. }, Ending::Done) => {
                format!("Deleted: volume {described} and all data on it. This cannot be undone.")
            }
            (VolumeAction::Free { .. }, Ending::Done) => {
                notes.push(format!(
                    "Kept: volume {described}, now free. storage attach puts it on another server; storage destroy removes it."
                ));
                if !(volume.gone && matches!(action, Action::Destroy { purge: true, .. })) {
                    return (ending, n);
                }
                format!(
                    "volume {name} was not deleted: the machine it was on went in an earlier run, so this run only freed it; storage destroy {name} removes it"
                )
            }
            (_, Ending::Done) => return (ending, n),
            (VolumeAction::Destroy { .. }, _) => format!(
                "volume {name} was not deleted, or only at Vultr: storage destroy {name} finishes it"
            ),
            (VolumeAction::Free { .. }, _) if purged => format!(
                "volume {name} was not deleted: storage destroy {name} removes it once Vultr shows it free"
            ),
            (VolumeAction::Attach { .. }, _) => format!(
                "volume {name} is not attached to the new machine of {server}: storage attach {name} {server} puts it on"
            ),
            _ => return (ending, n),
        };
        notes.push(note);
        (ending, n)
    }

    /// The server's apply that mounts the volume on its machine, read from the stored state:
    /// after a replace the machine is new, and only the store knows its id. A volume Vultr no
    /// longer lists has nothing to mount.
    pub(super) fn mount_held(
        &self,
        p: &Prepared,
        name: &ServerName,
        notes: &mut Vec<String>,
    ) -> Result<()> {
        if p.volume.as_ref().is_some_and(|v| v.lost.get()) {
            return Ok(());
        }
        let instance = self
            .stored_instance(name)?
            .ok_or_else(|| Error::failure(format!("{name} has no machine recorded to mount on")))?;
        self.mount_volume(name, &instance, notes)
    }

    fn stored_instance(&self, name: &ServerName) -> Result<Option<String>> {
        let mut snapshot = self.store.load(&Want {
            states: BTreeSet::from([name.clone()]),
            volume_states: BTreeSet::new(),
        })?;
        let state = snapshot.servers.remove(name).and_then(|row| row.state);
        Ok(state.and_then(|s| s.output("instance_id").map(str::to_owned)))
    }
}
