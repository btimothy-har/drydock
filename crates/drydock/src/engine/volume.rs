//! A volume's own work, over its own OpenTofu stack and its item in 1Password and never a server's:
//! `storage new`, `attach`, `grow` and `destroy` (`move` is in `move_volume`). A plan reads the
//! item and the folder and changes nothing. A run stores first what a killed run left, then reads
//! Vultr anew (`tofu apply -refresh-only`, kept only while Vultr still lists the volume) and
//! decides on what Vultr said, never on a record that may be stale. Each apply's plan is read first
//! and must be exactly the change asked: no volume that holds data is replaced, and none is made
//! again empty in its place. Every record 1Password gets is built from the state's outputs.

use std::collections::{BTreeMap, BTreeSet};

use drydock_core::error::{Error, Result};
use drydock_core::types::{DiskSerial, NonEmpty, ServerName, VendorWord, VolumeKind, VolumeName};
use serde_json::Value;

use super::event::{Ending, Event};
use super::move_volume::refuse_unfinished;
use super::plan::{Account, Plan, Step, VOLUME, Verb};
use super::record::{Left, settle, unreadable};
use super::{Engine, NO_SETTINGS};
use crate::model::{Settings, VolumeFile};
use crate::remote::Remote;
use crate::server_request::on_machine;
use crate::store::{ServerRow, Snapshot, StateFile, VolumeRow, VolumeWrite, Want};
use crate::tofu::volume::{VOLUME_TYPE, Volume, inputs, kind_of, kind_word};
use crate::tofu::{self, Mode, PlannedChange, Tofu};
use crate::vendor::Vendors;
use crate::workdir::{ASIDE, Lock, VolumeDir};

/// Vultr grows a volume by at least this much, and never shrinks one.
const LEAST_GROWTH_GB: u32 = 5;

/// How often a server's destroy reads Vultr for its volume to be free (Vultr frees it a few
/// seconds after the machine goes), `volume_pause` apart.
const FREE_TRIES: u32 = 12;

const HELD: &str = "the folder is held until the step that ends it";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VolumeAction {
    /// A volume attached to nothing, in `region`, or in the settings' default region with none.
    New {
        name: VolumeName,
        size_gb: u32,
        kind: VolumeKind,
        region: Option<VendorWord>,
    },
    /// Attaches a free volume, live, to a server of its region.
    Attach {
        name: VolumeName,
        server: ServerName,
    },
    /// Grows a volume in place, attached or free.
    Grow { name: VolumeName, size_gb: u32 },
    /// Moves all that is on a server's volume `name` to the free, empty volume `to`, which takes
    /// its place; `name` is taken off the server and keeps its data.
    Move { name: VolumeName, to: VolumeName },
    /// Removes a free volume and all data on it.
    Destroy { name: VolumeName },
    /// Waits for Vultr to show the volume free after its server's machine went, and records it.
    Free { name: VolumeName },
}

impl VolumeAction {
    pub fn name(&self) -> &VolumeName {
        match self {
            VolumeAction::New { name, .. }
            | VolumeAction::Attach { name, .. }
            | VolumeAction::Grow { name, .. }
            | VolumeAction::Move { name, .. }
            | VolumeAction::Destroy { name }
            | VolumeAction::Free { name, .. } => name,
        }
    }
}

// Everything a volume's action holds from its start to its end.
pub(super) struct Held<'l> {
    // Where `storage new` makes the volume.
    region: VendorWord,
    // Whether 1Password holds the volume's item.
    listed: bool,
    dir: Option<VolumeDir<'l>>,
    // The record the action starts from: the folder's when a leftover is stored first, else the
    // item's; none before `storage new` has stored one.
    record: Option<VolumeFile>,
    left: Option<Left>,
    // A destroy killed after Vultr removed the volume and before 1Password forgot it: the folder's
    // state no longer holds the volume. Its run asks Vultr anew from `stored` before it forgets.
    removed: bool,
    // A wait found that Vultr no longer lists the volume: its record is not written.
    lost: bool,
    // The state 1Password holds for the volume.
    stored: Option<StateFile>,
    // The row of the server an attach is for.
    target: Option<ServerRow>,
    // Another volume 1Password records on that server's instance.
    target_holds: Option<VolumeName>,
    // Another volume 1Password records on the machine that this one is on.
    beside: Option<VolumeName>,
}

impl<'l> Held<'l> {
    pub(super) fn state(&self) -> Result<Option<StateFile>> {
        self.dir().state()
    }

    fn dir(&self) -> &VolumeDir<'l> {
        self.dir.as_ref().expect(HELD)
    }
}

// What a refusal says of the server an instance is: its name when the record knows it.
fn holder(record: &VolumeFile, instance: &str) -> String {
    match &record.server {
        Some(server)
            if record
                .instance
                .as_ref()
                .is_some_and(|i| i.as_str() == instance) =>
        {
            server.to_string()
        }
        _ => format!("instance {instance}"),
    }
}

fn volume_of<'v>(
    name: &'v VolumeName,
    record: &'v VolumeFile,
    attached_to: Option<&'v str>,
) -> Volume<'v> {
    Volume {
        name,
        region: record.region.as_str(),
        size_gb: record.size_gb,
        kind: record.kind,
        attached_to,
    }
}

// Rule of every volume apply: the volume's own plan, read just before the apply, is exactly the
// change the command asks (new: create; attach and grow: update; destroy: delete). Anything else
// is refused, a plan with no change of the volume or with an action not known here included: a
// replace or a delete would lose a volume that holds data, a create would make an empty one.
fn read_plan(action: &VolumeAction, change: Option<PlannedChange>) -> Result<PlannedChange> {
    let name = action.name();
    let asked = match action {
        VolumeAction::New { .. } => "create",
        VolumeAction::Destroy { .. } => "delete",
        _ => "update",
    };
    let change = change.ok_or_else(|| {
        Error::failure(format!(
            "the plan shows no change of volume {name}, not the {asked} asked: nothing was applied"
        ))
    })?;
    let actions: Vec<&str> = change.actions.iter().map(String::as_str).collect();
    match actions.as_slice() {
        [one] if *one == asked => Ok(change),
        ["create"] => Err(Error::failure(format!(
            "the plan would make a new volume {name}: only storage new makes one"
        ))),
        shown if shown.contains(&"delete") => Err(Error::failure(format!(
            "the plan would replace volume {name} and lose its data: drydock never does that"
        ))),
        shown => Err(Error::failure(format!(
            "the plan for volume {name} is {}, not the {asked} asked: nothing was applied",
            shown.join(" and ")
        ))),
    }
}

fn attached(values: &Value) -> &str {
    values["attached_to_instance"].as_str().unwrap_or("")
}

fn size_gb(values: &Value) -> Option<u64> {
    values["size_gb"].as_u64()
}

// The attach's own plan, once `read_plan` found it an update: the volume goes from free to
// `instance`, and nothing that moves or loses data changes. Vultr's console may have attached it
// since the refresh, and the provider would then move it off that machine. A label renamed in the
// console is no risk, and is not looked at.
fn attaches_only(change: &PlannedChange, instance: &str) -> bool {
    attached(&change.before).is_empty()
        && attached(&change.after) == instance
        && ["size_gb", "region", "block_type"].iter().all(|key| {
            change
                .after
                .get(key)
                .is_none_or(|a| Some(a) == change.before.get(key))
        })
}

// The grow's own plan, once `read_plan` found it an update: the volume grows to `size_gb`, by at
// least Vultr's least growth, and stays where it is. A grow in the console since the refresh would
// otherwise send a shrink.
fn grows_only(change: &PlannedChange, to: u32) -> bool {
    attached(&change.before) == attached(&change.after)
        && size_gb(&change.after) == Some(u64::from(to))
        && size_gb(&change.before)
            .is_some_and(|from| from + u64::from(LEAST_GROWTH_GB) <= u64::from(to))
}

impl<'a> Engine<'a> {
    /// The volumes on `instance`: each one whose item records it there, or whose folder holds a
    /// state newer than its item's (a run killed before it stored) that Vultr attached there.
    pub(super) fn volumes_on(
        &self,
        lock: &Lock,
        volumes: &BTreeMap<VolumeName, VolumeRow>,
        instance: &str,
    ) -> Result<Vec<VolumeName>> {
        let mut on = Vec::new();
        for (name, row) in volumes {
            let recorded = row.record.instance.as_ref().map(|i| i.as_str());
            let dir = self.workdir.volume(lock, name, Some(row))?;
            let newer = dir
                .state()?
                .filter(|state| state.serial() > row.state_serial);
            let seen = newer
                .as_ref()
                .map_or(recorded, |state| state.output("attached_to"));
            if seen == Some(instance) {
                on.push(name.clone());
            }
        }
        Ok(on)
    }

    /// What the volume's action would do, read from 1Password and the volume's folder alone:
    /// nothing is read from Vultr and nothing is written.
    pub fn plan_volume(&self, action: &VolumeAction) -> Result<Plan> {
        tofu::require_installed(self.runner)?;
        let lock = self.workdir.lock()?;
        if let VolumeAction::Move { name, to } = action {
            return self.move_plan(&lock, name, to);
        }
        self.volume_plan_under(&lock, action)
    }

    /// Does the plan, one event per step, as `run` does a server's. An `Err` means the plan was
    /// refused or nothing could start, and nothing was done.
    pub fn run_volume(
        &self,
        action: &VolumeAction,
        shown: &Plan,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> Result<Ending> {
        emit(Event::Preparing);
        let lock = self.workdir.lock()?;
        if let VolumeAction::Move { name, to } = action {
            return self.run_move(&lock, name, to, shown, emit, stop);
        }
        let (ending, _) = self.volume_steps(&lock, action, &shown.steps, 0, emit, stop)?;
        emit(Event::Finished { ending });
        Ok(ending)
    }

    /// `plan_volume` under a lock the caller holds, for a server's plan that has volume rows.
    pub(super) fn volume_plan_under(&self, lock: &Lock, action: &VolumeAction) -> Result<Plan> {
        self.volume_plan_beside(lock, action, None)
    }

    /// The same for a volume that is attached to a server which already holds `beside`: a move's
    /// new one.
    pub(super) fn volume_plan_beside(
        &self,
        lock: &Lock,
        action: &VolumeAction,
        beside: Option<&VolumeName>,
    ) -> Result<Plan> {
        let held = self.prepare_volume(lock, action, beside)?;
        self.volume_plan(&held, action)
    }

    /// Runs `rows`, the steps of the volume's plan, under a lock the caller holds; the first is
    /// step `first` of the caller's plan, and every event is numbered so. Says how they ended,
    /// and whether a wait found that Vultr no longer lists the volume. An `Err` means the rows
    /// are not the plan's now, or nothing could start; a failed step is told as `StepFailed` and
    /// ends it `Failed`.
    pub(super) fn volume_steps(
        &self,
        lock: &Lock,
        action: &VolumeAction,
        rows: &[Step],
        first: usize,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> Result<(Ending, bool)> {
        self.volume_steps_beside(lock, action, None, rows, first, emit, stop)
    }

    /// The same for the plan of `volume_plan_beside`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn volume_steps_beside(
        &self,
        lock: &Lock,
        action: &VolumeAction,
        beside: Option<&VolumeName>,
        rows: &[Step],
        first: usize,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> Result<(Ending, bool)> {
        let mut held = self.prepare_volume(lock, action, beside)?;
        let planned = self.volume_plan(&held, action)?.steps;
        // A new server mounts the volume itself, after its install.
        let (head, mounts) = planned.split_at(rows.len().min(planned.len()));
        if head != rows || !mounts.iter().all(Step::mounts_a_volume) {
            return Err(Error::failure(
                "the plan changed since it was shown: run the same command again",
            ));
        }
        let mut ending = Ending::Done;
        for (n, s) in rows.iter().enumerate() {
            if stop() {
                ending = Ending::Stopped;
                break;
            }
            let step = first + n;
            emit(Event::StepStarted { step });
            let more = rows[n + 1..].iter().any(|r| r.account != Account::Server);
            if let Err(e) = self.volume_step(lock, &mut held, action, s, step, more, emit) {
                emit(Event::StepFailed {
                    step,
                    message: e.message,
                });
                ending = Ending::Failed;
                break;
            }
            emit(Event::StepDone { step });
        }
        // A folder whose state 1Password does not hold stays, and the next run stores it first.
        if let Some(dir) = held.dir.take()
            && let Err(e) = dir.release()
        {
            emit(Event::Note { message: e.message });
            ending = Ending::Failed;
        }
        Ok((ending, held.lost))
    }

    // Reads 1Password and the volume's folder, and settles what is in the folder, as a server's
    // `prepare` does. An attach also reads the server's row, with its state.
    pub(super) fn prepare_volume<'l>(
        &self,
        lock: &'l Lock,
        action: &VolumeAction,
        allowed: Option<&VolumeName>,
    ) -> Result<Held<'l>> {
        let name = action.name();
        let server = match action {
            VolumeAction::Attach { server, .. } => Some(server),
            _ => None,
        };
        let mut snapshot = self.store.load(&Want {
            states: server.into_iter().cloned().collect(),
            volume_states: BTreeSet::from([name.clone()]),
        })?;
        let settings = (snapshot.settings.take()).ok_or_else(|| Error::failure(NO_SETTINGS))?;
        let beside = Self::beside(&snapshot, name);
        if let (VolumeAction::Grow { size_gb, .. }, Some(other)) = (action, &beside) {
            self.refuse_grow_in_a_move(&settings, &snapshot, name, *size_gb, other)?;
        }
        let target = server.and_then(|server| snapshot.servers.remove(server));
        // Another volume on the target's instance, as its item or a killed run's leftover says.
        let row = snapshot.volumes.remove(name);
        let target_holds = match target
            .as_ref()
            .and_then(|row| row.state.as_ref()?.output("instance_id"))
        {
            Some(instance) => (self
                .volumes_on(lock, &snapshot.volumes, instance)?
                .into_iter())
            .find(|on| Some(on) != allowed),
            None => None,
        };
        let mut dir = self.workdir.volume(lock, name, row.as_ref())?;
        dir.claim(self.item.vault_id()?)?;
        if tofu::still_running(&dir.state_path()) {
            return Err(Error::failure(format!(
                "an OpenTofu run for volume {name} from an earlier drydock is still going on: wait for it to end, then run this again"
            )));
        }
        let mut left = settle(&dir, name, row.as_ref())?;
        let folder = dir.folder().display().to_string();
        let found = dir.state().map_err(|e| unreadable(&dir, e))?;
        let lost = left.is_some()
            && found
                .as_ref()
                .is_some_and(|state| !state.holds_the_volume());
        let removed = lost && matches!(action, VolumeAction::Destroy { .. });
        if lost && !removed {
            return Err(Error::failure(format!(
                "{folder} holds a state of volume {name} without the volume, though 1Password's has it: it is not stored; {ASIDE}"
            )));
        }
        if removed {
            left = None;
        }
        // A leftover's record is what Vultr said in its state; the folder's record adds only the
        // server's name its instance was recorded with.
        let row_record = row.as_ref().map(|r| r.record.clone());
        let record = match (&left, found) {
            (Some(_), Some(state)) => {
                let known = dir.record().map_err(|e| unreadable(&dir, e))?;
                let mut record =
                    vultr_record(name, &state, known.as_ref().or(row_record.as_ref()))?;
                // The folder's record names the server its run was to attach the volume to, which
                // is no sign that the volume was ever there.
                if record.instance.is_none() {
                    record.server = row_record.as_ref().and_then(|row| row.server.clone());
                }
                Some(record)
            }
            _ => row_record,
        };
        let region = match action {
            VolumeAction::New {
                region: Some(region),
                ..
            } => region.clone(),
            _ => settings.defaults.region.clone(),
        };
        if let (VolumeAction::New { size_gb, kind, .. }, Some(made), Some(_)) =
            (action, &record, &left)
            && (made.size_gb, made.kind, &made.region) != (*size_gb, *kind, &region)
        {
            return Err(Error::failure(format!(
                "an earlier storage new made volume {name} with {} GB, {}, in {}: run it again with those to finish it",
                made.size_gb,
                kind_word(made.kind),
                made.region
            )));
        }
        Ok(Held {
            region,
            listed: row.is_some(),
            dir: Some(dir),
            record,
            left,
            removed,
            lost: false,
            stored: row.and_then(|r| r.state),
            target,
            target_holds,
            beside,
        })
    }

    fn volume_plan(&self, held: &Held, action: &VolumeAction) -> Result<Plan> {
        let name = action.name();
        let step = |account, verb, what: String| Step {
            account,
            verb,
            target: format!("{VOLUME}{what}"),
            undo: None,
            server: None,
            footnote: None,
        };
        let record_row = || step(Account::OnePassword, Verb::Record, name.to_string());
        let known = || {
            held.record
                .as_ref()
                .ok_or_else(|| Error::failure(format!("1Password holds no volume named {name}")))
        };
        let (title, rows) = match action {
            VolumeAction::New {
                size_gb,
                kind,
                region,
                ..
            } => {
                let what = format!("{name} ({size_gb} GB, {})", kind_word(*kind));
                if held.listed && held.left.is_none() {
                    return Err(Error::failure(format!(
                        "volume {name} already exists: storage list shows it"
                    )));
                }
                // A leftover of a `storage new` killed after Vultr made the volume is all there is
                // left to do: it is stored first.
                let rows = if held.left.is_some() {
                    Vec::new()
                } else {
                    let create = Step {
                        undo: Some(format!("drydock storage destroy {name}")),
                        ..step(Account::Vultr, Verb::Create, what.clone())
                    };
                    // A region a person gave is one of Vultr's: told here, not by OpenTofu after
                    // the yes.
                    if let Some(region) = region {
                        let key = self.item.field("vultr api key")?;
                        Vendors::new(self.runner).vultr_region(key, region.as_str())?;
                    }
                    vec![create, record_row()]
                };
                (format!("New volume {what}"), rows)
            }
            VolumeAction::Attach { server, .. } => {
                let record = known()?;
                self.target_instance(held, server)?;
                let target = held
                    .target
                    .as_ref()
                    .expect("a server with a machine has a row");
                if target.record.region != record.region {
                    return Err(Error::failure(format!(
                        "volume {name} is in {} and {server} in {}: a volume attaches only to a server of its own region",
                        record.region, target.record.region
                    )));
                }
                // Whether the volume is attached elsewhere is decided after the refresh: a record
                // of an attachment may be stale. Another volume on the server is refused here.
                if let Some(other) = &held.target_holds {
                    return Err(Error::failure(format!(
                        "{server} already holds volume {other}: one volume per server"
                    )));
                }
                let attach = step(
                    Account::Vultr,
                    Verb::Change,
                    format!("{name} (attach to {server})"),
                );
                (
                    format!("Attach volume {name} to {server}"),
                    vec![attach, record_row(), Step::mount(name).on(server)],
                )
            }
            VolumeAction::Grow { size_gb, .. } => {
                // Whether the grow is enough, or already done, is decided on Vultr's size after
                // the refresh: the record's may be stale.
                let what = format!("{name} ({} GB to {size_gb} GB)", known()?.size_gb);
                let mut rows = vec![
                    step(Account::Vultr, Verb::Change, what.clone()),
                    record_row(),
                ];
                // Only a volume on a server's machine has a filesystem to grow there; whether
                // it still is, is decided after the refresh.
                if let (Some(_), Some(server)) = (&known()?.instance, &known()?.server) {
                    rows.push(Step::grow(name).on(server));
                }
                (format!("Grow volume {what}"), rows)
            }
            VolumeAction::Destroy { .. } => {
                // Whether it is free is decided after the refresh, as for an attach.
                let record = known()?;
                let what = format!("{name} ({} GB, {})", record.size_gb, kind_word(record.kind));
                let rows = vec![
                    step(Account::Vultr, Verb::Remove, what.clone()),
                    step(Account::OnePassword, Verb::Remove, name.to_string()),
                ];
                (format!("Remove volume {what}"), rows)
            }
            VolumeAction::Move { .. } => return Err(not_one_volumes()),
            VolumeAction::Free { .. } => {
                known()?;
                let wait = step(Account::Vultr, Verb::Wait, format!("{name} to be free"));
                (format!("Free volume {name}"), vec![wait, record_row()])
            }
        };
        let mut steps: Vec<Step> = held
            .left
            .iter()
            .map(|left| Step::volume_left_behind(name, left.repairs))
            .collect();
        steps.extend(rows);
        Ok(Plan { title, steps })
    }

    // Another volume that 1Password records on the machine `name` is on.
    fn beside(snapshot: &Snapshot, name: &VolumeName) -> Option<VolumeName> {
        let on = snapshot.volumes.get(name)?.record.instance.as_ref()?;
        snapshot
            .volumes
            .iter()
            .find(|(other, row)| *other != name && row.record.instance.as_ref() == Some(on))
            .map(|(other, _)| other.clone())
    }

    // A grow of one of the two volumes a move is between waits for its end, and a server whose
    // record names neither has no move. A server that does not answer is no hindrance to a grow
    // to the size the volume has: that one changes nothing at Vultr and reads it again, and is the
    // way to have a volume recorded that was taken off in Vultr's console.
    fn refuse_grow_in_a_move(
        &self,
        settings: &Settings,
        snapshot: &Snapshot,
        name: &VolumeName,
        size_gb: u32,
        other: &VolumeName,
    ) -> Result<()> {
        let record = &snapshot.volumes[name].record;
        let Some((server, row)) = record
            .server
            .as_ref()
            .and_then(|server| snapshot.servers.get_key_value(server))
        else {
            return Ok(());
        };
        let volumes = snapshot
            .volumes
            .iter()
            .map(|(name, row)| (name, &row.record));
        let instance = record.instance.as_ref().map(|i| i.as_str());
        let Ok(Some(on)) = on_machine(instance, volumes, row.record.volume.as_ref()) else {
            return Ok(());
        };
        let asked = self
            .login_to(settings, server, &row.record)
            .and_then(|login| Remote::new(&login).move_status());
        match asked {
            Ok(status) => refuse_unfinished(status.as_ref(), &on.data.serial),
            Err(_) if size_gb == record.size_gb => Ok(()),
            Err(e) => Err(Error::failure(format!(
                "1Password has volumes {name} and {other} both on {server}, and drydock could not ask it whether a move between them has ended: {}\nIf one of them was taken off in Vultr's console, run drydock storage grow with its name and its present size first, which only reads Vultr again",
                e.message
            ))),
        }
    }

    // The instance of the server an attach is for, from the state 1Password holds for it.
    fn target_instance<'h>(&self, held: &'h Held, server: &ServerName) -> Result<&'h str> {
        held.target
            .as_ref()
            .and_then(|row| row.state.as_ref())
            .and_then(|state| state.output("instance_id"))
            .ok_or_else(|| {
                Error::failure(format!(
                    "{server} has no machine in 1Password: storage attach puts a volume on a server drydock made"
                ))
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn volume_step<'l>(
        &self,
        lock: &'l Lock,
        held: &mut Held<'l>,
        action: &VolumeAction,
        s: &Step,
        step: usize,
        more: bool,
        emit: &mut dyn FnMut(Event),
    ) -> Result<()> {
        let name = action.name();
        match (s.account, s.verb) {
            (Account::OnePassword, Verb::Remove) => {
                self.store.forget_volume(name)?;
                held.dir.take().expect(HELD).clear()
            }
            // A volume Vultr no longer lists keeps its item as it was.
            (Account::OnePassword, _) if held.lost => Ok(()),
            (Account::OnePassword, _) => {
                let stored = self.store_volume(held, action)?;
                // The rest of the plan works on the state now stored, in the folder again.
                if more {
                    let mut dir = self.workdir.volume(lock, name, None)?;
                    dir.claim(self.item.vault_id()?)?;
                    dir.put_state(&stored)?;
                    held.dir = Some(dir);
                }
                Ok(())
            }
            (Account::Server, Verb::Mount) => self.mount_attached(held, action, step, emit),
            (Account::Server, _) => self.grow_attached(held, action, step, emit),
            _ => self.change_volume(lock, held, action, step, emit),
        }
    }

    // The server's apply that mounts the volume the attach put on it. The volume stays attached
    // when the server cannot do it, and the same command again finds it so and runs only this.
    fn mount_attached(
        &self,
        held: &Held,
        action: &VolumeAction,
        step: usize,
        emit: &mut dyn FnMut(Event),
    ) -> Result<()> {
        let VolumeAction::Attach { name, server } = action else {
            return Err(Error::failure("only an attach mounts a volume"));
        };
        let instance = self.target_instance(held, server)?;
        let mut notes = Vec::new();
        let mounted = self.mount_volume(server, instance, &mut notes);
        Self::told(step, &mut notes, emit);
        mounted.map_err(|e| {
            Error::failure(format!(
                "{}: volume {name} stays attached to {server}: run the same command again to mount it",
                e.message
            ))
        })
    }

    // The server's apply that grows the filesystem of the volume a grow made larger, when the
    // refresh found the volume on a server's machine. The volume stays grown when the server
    // cannot do it, and the same command again, which finds the size already made, runs this.
    fn grow_attached(
        &self,
        held: &Held,
        action: &VolumeAction,
        step: usize,
        emit: &mut dyn FnMut(Event),
    ) -> Result<()> {
        let VolumeAction::Grow { name, .. } = action else {
            return Err(Error::failure("only a grow grows a filesystem"));
        };
        let record = held.record.as_ref().expect("a grow has a record");
        let mut notes = Vec::new();
        let grown = match (&record.instance, &record.server) {
            (None, _) => {
                notes.push(format!(
                    "volume {name} is free at Vultr: the server has nothing to grow"
                ));
                Ok(())
            }
            (Some(instance), None) => {
                notes.push(format!(
                    "volume {name} is on instance {instance}, which no server of drydock's holds: no server was told to grow its filesystem"
                ));
                Ok(())
            }
            (Some(instance), Some(server)) => self
                .grow_volume(server, instance.as_str(), &mut notes)
                .map_err(|e| {
                    Error::failure(format!(
                        "{}: volume {name} is grown: run the same command again to grow its filesystem",
                        e.message
                    ))
                }),
        };
        Self::told(step, &mut notes, emit);
        grown
    }

    // The Vultr row: the volume made, attached, grown or removed by its own stack.
    fn change_volume(
        &self,
        lock: &Lock,
        held: &mut Held,
        action: &VolumeAction,
        step: usize,
        emit: &mut dyn FnMut(Event),
    ) -> Result<()> {
        let name = action.name();
        let recipe = self.workdir.unpack_volume_recipe(lock)?;
        let tofu_of = |held: &Held, volume: &Volume| -> Result<Tofu<'a>> {
            Ok(Tofu::new(
                self.runner,
                recipe.clone(),
                held.dir().state_path(),
                inputs(volume, self.item)?,
            ))
        };
        let mut said = Vec::new();
        match action {
            VolumeAction::New { size_gb, kind, .. } => {
                let volume = Volume {
                    name,
                    region: held.region.as_str(),
                    size_gb: *size_gb,
                    kind: *kind,
                    attached_to: None,
                };
                let tofu = tofu_of(held, &volume)?;
                tofu.init()?;
                tofu.plan_to_apply(Mode::Apply)?;
                read_plan(action, tofu.planned_change(VOLUME_TYPE)?)?;
                self.apply_volume(&tofu, step, emit)
            }
            VolumeAction::Attach { server, .. } => {
                let record = held.record.clone().expect("an attach has a record");
                let read = tofu_of(held, &volume_of(name, &record, None))?;
                let refreshed = self.refresh_volume(&read, held, &mut said);
                Self::told(step, &mut said, emit);
                let at = vultr_record(name, &listed(held, name, refreshed?)?, Some(&record))?;
                let instance = self.target_instance(held, server)?.to_owned();
                if let Some(other) = at.instance.as_ref().filter(|on| on.as_str() != instance) {
                    return Err(Error::failure(format!(
                        "volume {name} is attached to {}: it is freed when that server is destroyed",
                        holder(&record, other.as_str())
                    )));
                }
                let attached = VolumeFile {
                    instance: Some(NonEmpty::try_from(instance.clone()).map_err(Error::failure)?),
                    server: Some(server.clone()),
                    ..at
                };
                // A rerun after a kill, or the console, did the attach: only its record is left.
                if at.instance.is_some() {
                    held.record = Some(attached);
                    return Ok(());
                }
                let tofu = tofu_of(held, &volume_of(name, &attached, Some(&instance)))?;
                tofu.plan_to_apply(Mode::Apply)?;
                let change = read_plan(action, tofu.planned_change(VOLUME_TYPE)?)?;
                if !attaches_only(&change, &instance) {
                    return Err(Error::failure(format!(
                        "volume {name} changed at Vultr since it was read: its plan does more than attach it to {server}; nothing was applied: run this again"
                    )));
                }
                self.apply_recorded(&tofu, held, attached, step, emit)
            }
            VolumeAction::Grow { size_gb, .. } => {
                let record = held.record.clone().expect("a grow has a record");
                let read = tofu_of(held, &volume_of(name, &record, None))?;
                let refreshed = self.refresh_volume(&read, held, &mut said);
                Self::told(step, &mut said, emit);
                let at = vultr_record(name, &listed(held, name, refreshed?)?, Some(&record))?;
                // A rerun after a kill, or the console, did the grow: only its record is left.
                if *size_gb == at.size_gb {
                    held.record = Some(at);
                    return Ok(());
                }
                if *size_gb < at.size_gb + LEAST_GROWTH_GB {
                    return Err(too_little(name, at.size_gb));
                }
                let grown = VolumeFile {
                    size_gb: *size_gb,
                    ..at
                };
                let tofu = tofu_of(held, &volume_of(name, &grown, None))?;
                tofu.plan_to_apply(Mode::Apply)?;
                let change = read_plan(action, tofu.planned_change(VOLUME_TYPE)?)?;
                if !grows_only(&change, *size_gb) {
                    return Err(Error::failure(format!(
                        "volume {name} changed at Vultr since it was read: its plan does more than grow it to {size_gb} GB; nothing was applied: run this again"
                    )));
                }
                self.apply_recorded(&tofu, held, grown, step, emit)
            }
            VolumeAction::Destroy { .. } => {
                let record = held.record.clone().expect("a destroy has a record");
                // The folder's state lost the volume, by this destroy's own apply: Vultr is asked
                // anew from 1Password's state. The leftover is the evidence of that apply, so it
                // is put back unless Vultr still lists the volume.
                let leftover = if held.removed {
                    let stored = held.stored.as_ref().ok_or_else(|| {
                        Error::failure(format!("1Password holds no state of volume {name}"))
                    })?;
                    let leftover = held.dir().state()?;
                    held.dir().put_state(stored)?;
                    leftover
                } else {
                    None
                };
                let tofu = tofu_of(held, &volume_of(name, &record, None))?;
                let refreshed = self.refresh_volume(&tofu, held, &mut said);
                Self::told(step, &mut said, emit);
                if let Some(leftover) = &leftover
                    && !matches!(refreshed, Ok(Some(_)))
                {
                    held.dir().put_state(leftover)?;
                }
                let refreshed = refreshed?;
                // Only after its own delete is a volume Vultr no longer lists forgotten.
                if refreshed.is_none() && held.removed {
                    return Ok(());
                }
                let state = listed(held, name, refreshed)?;
                if let Some(instance) = state.output("attached_to") {
                    let on = holder(&record, instance);
                    return Err(Error::failure(match &held.beside {
                        Some(other) => format!(
                            "volume {name} is attached to {on}, and so is volume {other}: only a volume that is free is destroyed. A move between them that has begun takes the old one off when it is run again; one that a move refused is taken off in Vultr's console"
                        ),
                        None => {
                            format!("volume {name} is attached to {on}: destroy that server first")
                        }
                    }));
                }
                tofu.plan_to_apply(Mode::Destroy)?;
                let change = read_plan(action, tofu.planned_change(VOLUME_TYPE)?)?;
                if !attached(&change.before).is_empty() {
                    return Err(Error::failure(format!(
                        "volume {name} is attached at Vultr since it was read: nothing was removed; destroy that server first"
                    )));
                }
                self.apply_volume(&tofu, step, emit)
            }
            VolumeAction::Move { .. } => Err(not_one_volumes()),
            // A give-up leaves the item as it was, attached: the next flow reads Vultr again. A
            // volume Vultr no longer lists ends the wait: the server's destroy goes on.
            VolumeAction::Free { .. } => {
                let record = held.record.clone().expect("a wait has a record");
                let tofu = tofu_of(held, &volume_of(name, &record, None))?;
                for tried in 1..=FREE_TRIES {
                    let state = self.refresh_volume(&tofu, held, &mut said);
                    Self::told(step, &mut said, emit);
                    let Some(state) = state? else {
                        held.lost = true;
                        return Ok(());
                    };
                    if state.output("attached_to").is_none() {
                        return Ok(());
                    }
                    if tried < FREE_TRIES {
                        std::thread::sleep(self.volume_pause);
                    }
                }
                Err(Error::failure(format!(
                    "Vultr still shows volume {name} attached after {FREE_TRIES} tries: it stays recorded as attached, and the next flow reads Vultr again"
                )))
            }
        }
    }

    // Vultr is read anew; what it said is kept in the folder only while it still lists the
    // volume, and `None` says it does not.
    fn refresh_volume(
        &self,
        tofu: &Tofu,
        held: &Held,
        said: &mut Vec<String>,
    ) -> Result<Option<StateFile>> {
        tofu.init()?;
        let copy = tofu.refresh(said)?;
        held.dir().take_refreshed(&copy)
    }

    fn told(step: usize, said: &mut Vec<String>, emit: &mut dyn FnMut(Event)) {
        for event in Event::output(step, std::mem::take(said)) {
            emit(event);
        }
    }

    fn apply_volume(&self, tofu: &Tofu, step: usize, emit: &mut dyn FnMut(Event)) -> Result<()> {
        let mut said = Vec::new();
        let applied = tofu.apply(&mut said);
        Self::told(step, &mut said, emit);
        applied.map(|_| ())
    }

    // The record an attach or a grow makes goes in the folder before its apply, so that a run
    // killed during the apply leaves what it was for.
    fn apply_recorded(
        &self,
        tofu: &Tofu,
        held: &mut Held,
        record: VolumeFile,
        step: usize,
        emit: &mut dyn FnMut(Event),
    ) -> Result<()> {
        held.dir().put_record(&record)?;
        held.record = Some(record);
        self.apply_volume(tofu, step, emit)
    }

    // Stores the folder's state with the record it makes, and ends the folder once 1Password
    // holds it; the state is given back. When the store refuses, the folder stays, and the error
    // says so.
    fn store_volume(&self, held: &mut Held, action: &VolumeAction) -> Result<StateFile> {
        let name = action.name();
        let dir = held.dir.take().expect(HELD);
        let folder = dir.folder().to_owned();
        let state = dir.state()?.ok_or_else(|| {
            Error::failure(format!(
                "{} holds no state of volume {name} to store",
                folder.display()
            ))
        })?;
        let record = vultr_record(name, &state, held.record.as_ref())?;
        held.record = Some(record.clone());
        let write = VolumeWrite {
            volume: name.clone(),
            record,
            state: Some(state.clone()),
        };
        dir.write_through(self.store, write).map_err(|e| {
            Error::failure(format!(
                "{}; the state stays in {}: run the same command again",
                e.message,
                folder.display()
            ))
        })?;
        Ok(state)
    }
}

// The record of what Vultr said at the last refresh or apply, every field from the state's
// outputs. The server's name is kept from `known` while the instance is the one it was recorded
// with, and once the volume is free: it then says where the volume was.
fn vultr_record(
    name: &VolumeName,
    state: &StateFile,
    known: Option<&VolumeFile>,
) -> Result<VolumeFile> {
    let output = |key: &str| {
        state
            .output(key)
            .ok_or_else(|| Error::failure(format!("the state of volume {name} has no {key}")))
    };
    let size = output("size_gb")?;
    let kind = output("kind")?;
    let instance = state
        .output("attached_to")
        .map(|i| NonEmpty::try_from(i.to_owned()))
        .transpose()
        .map_err(Error::failure)?;
    let server = known
        .filter(|known| instance.is_none() || known.instance == instance)
        .and_then(|known| known.server.clone());
    Ok(VolumeFile {
        region: VendorWord::try_from(output("region")?.to_owned()).map_err(Error::failure)?,
        size_gb: size.parse().map_err(|_| {
            Error::failure(format!(
                "the state of volume {name} has a size of {size} GB"
            ))
        })?,
        kind: kind_of(kind).ok_or_else(|| {
            Error::failure(format!(
                "the state of volume {name} has a kind drydock does not know: {kind}"
            ))
        })?,
        mount_id: DiskSerial::try_from(output("mount_id")?.to_owned()).map_err(Error::failure)?,
        instance,
        server,
    })
}

// The refreshed state, or the refusal that Vultr no longer lists the volume.
fn listed(held: &Held, name: &VolumeName, refreshed: Option<StateFile>) -> Result<StateFile> {
    refreshed.ok_or_else(|| {
        let id = held.dir().state().ok().flatten();
        let id = id.as_ref().and_then(|state| state.output("id"));
        Error::failure(format!(
            "Vultr no longer lists the volume {name}{}",
            id.map(|id| format!(" ({id})")).unwrap_or_default()
        ))
    })
}

fn not_one_volumes() -> Error {
    Error::failure("a move is run over two volumes and their server")
}

fn too_little(name: &VolumeName, from: u32) -> Error {
    Error::failure(format!(
        "volume {name} is {from} GB: a grow is at least {LEAST_GROWTH_GB} GB more (Vultr's rule), so {} GB or more",
        from + LEAST_GROWTH_GB
    ))
}
