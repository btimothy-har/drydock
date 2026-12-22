//! A volume's own work, over its own OpenTofu stack and its item in 1Password and never a
//! server's: `storage new`, `attach`, `grow` and `destroy`. A plan reads the item and the folder
//! and changes nothing. A run stores first what a killed run left, then reads Vultr anew (`tofu
//! apply -refresh-only`, kept only while Vultr still lists the volume) before it decides, and
//! refuses a plan that would create, replace or delete a volume where the command does not: no
//! volume that holds data is replaced, and none is made again empty in its place.

use std::collections::BTreeSet;

use drydock_core::error::{Error, Result};
use drydock_core::types::{DiskSerial, NonEmpty, ServerName, VendorWord, VolumeKind, VolumeName};
use serde_json::Value;

use super::event::{Ending, Event};
use super::plan::{Account, Plan, Step, VOLUME, Verb};
use super::record::{Left, settle, unreadable};
use super::{Engine, NO_SETTINGS};
use crate::model::VolumeFile;
use crate::store::{ServerRow, StateFile, VolumeWrite, Want};
use crate::tofu::address::Action as Change;
use crate::tofu::volume::{VOLUME_TYPE, Volume, inputs, kind_word};
use crate::tofu::{self, Mode, PlannedChange, Summary, Tofu};
use crate::workdir::{ASIDE, Lock, VolumeDir};

/// Vultr grows a volume by at least this much, and never shrinks one.
const LEAST_GROWTH_GB: u32 = 5;

const HELD: &str = "the folder is held until the step that ends it";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VolumeAction {
    /// A volume in the settings' default region, attached to nothing.
    New {
        name: VolumeName,
        size_gb: u32,
        kind: VolumeKind,
    },
    /// Attaches a free volume, live, to a server of its region.
    Attach {
        name: VolumeName,
        server: ServerName,
    },
    /// Grows a volume in place, attached or free.
    Grow { name: VolumeName, size_gb: u32 },
    /// Removes a free volume and all data on it.
    Destroy { name: VolumeName },
}

impl VolumeAction {
    pub fn name(&self) -> &VolumeName {
        match self {
            VolumeAction::New { name, .. }
            | VolumeAction::Attach { name, .. }
            | VolumeAction::Grow { name, .. }
            | VolumeAction::Destroy { name } => name,
        }
    }
}

// Everything a volume's action holds from its start to its end.
struct Held<'l> {
    // Where `storage new` makes the volume: the settings' default region.
    region: VendorWord,
    // Whether 1Password holds the volume's item.
    listed: bool,
    dir: Option<VolumeDir<'l>>,
    // The record the action starts from: the folder's when a leftover is stored first, else the
    // item's; none before `storage new` has stored one.
    record: Option<VolumeFile>,
    left: Option<Left>,
    // A destroy killed after Vultr removed the volume and before 1Password forgot it: the folder's
    // state no longer holds the volume, and there is only the item left to remove.
    removed: bool,
    // The row of the server an attach is for.
    target: Option<ServerRow>,
    // Another volume 1Password records on that server's instance.
    target_holds: Option<VolumeName>,
}

impl<'l> Held<'l> {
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

// Rule of every volume apply: a plan that would replace a volume, or make or delete one where the
// command does not, is refused, for it would lose a volume that holds data or make an empty one.
fn refuse_unasked(action: &VolumeAction, plan: &Summary) -> Result<()> {
    let name = action.name();
    let destroy = matches!(action, VolumeAction::Destroy { .. });
    let new = matches!(action, VolumeAction::New { .. });
    for resource in plan.resources.iter().filter(|r| r.kind() == VOLUME_TYPE) {
        let loses = match resource.action {
            Change::Replace => true,
            Change::Delete => !destroy,
            Change::Create if !new => {
                return Err(Error::failure(format!(
                    "the plan would make a new volume {name}: only storage new makes one"
                )));
            }
            _ => false,
        };
        if loses {
            return Err(Error::failure(format!(
                "the plan would replace volume {name} and lose its data: drydock never does that"
            )));
        }
    }
    Ok(())
}

fn attached(values: &Value) -> &str {
    values["attached_to_instance"].as_str().unwrap_or("")
}

// The attach's own plan, read just before its apply: the volume goes from free to `instance` and
// nothing else changes. Vultr's console may have attached it since the refresh, and the provider
// would then move it off that machine.
fn attaches_only(change: Option<&PlannedChange>, instance: &str) -> bool {
    change.is_some_and(|c| {
        c.actions == ["update"]
            && attached(&c.before).is_empty()
            && attached(&c.after) == instance
            && c.before.as_object().is_some_and(|before| {
                before.iter().all(|(key, value)| {
                    key == "attached_to_instance" || c.after.get(key).is_none_or(|a| a == value)
                })
            })
    })
}

// The destroy's own plan, read just before its apply: it deletes a volume that is free.
fn removes_a_free_volume(change: Option<&PlannedChange>) -> bool {
    change.is_some_and(|c| c.actions == ["delete"] && attached(&c.before).is_empty())
}

impl<'a> Engine<'a> {
    /// What the volume's action would do, read from 1Password and the volume's folder alone:
    /// nothing is read from Vultr and nothing is written.
    pub fn plan_volume(&self, action: &VolumeAction) -> Result<Plan> {
        tofu::require_installed(self.runner)?;
        let lock = self.workdir.lock()?;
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
        let ending = self.volume_steps(&lock, action, &shown.steps, 0, emit, stop)?;
        emit(Event::Finished { ending });
        Ok(ending)
    }

    /// `plan_volume` under a lock the caller holds, for a server's plan that has volume rows.
    pub(super) fn volume_plan_under(&self, lock: &Lock, action: &VolumeAction) -> Result<Plan> {
        let held = self.prepare_volume(lock, action)?;
        self.volume_plan(&held, action)
    }

    /// Runs `rows`, the steps of the volume's plan, under a lock the caller holds; the first is
    /// step `first` of the caller's plan, and every event is numbered so. An `Err` means the
    /// rows are not the plan's now, or nothing could start; a failed step is told as
    /// `StepFailed` and ends it `Failed`.
    pub(super) fn volume_steps(
        &self,
        lock: &Lock,
        action: &VolumeAction,
        rows: &[Step],
        first: usize,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> Result<Ending> {
        let mut held = self.prepare_volume(lock, action)?;
        if self.volume_plan(&held, action)?.steps != rows {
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
            let more = n + 1 < rows.len();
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
        Ok(ending)
    }

    // Reads 1Password and the volume's folder, and settles what is in the folder, as a server's
    // `prepare` does. An attach also reads the server's row, with its state.
    fn prepare_volume<'l>(&self, lock: &'l Lock, action: &VolumeAction) -> Result<Held<'l>> {
        let name = action.name();
        let server = match action {
            VolumeAction::Attach { server, .. } => Some(server),
            _ => None,
        };
        let mut snapshot = self.store.load(&Want {
            states: server.into_iter().cloned().collect(),
            volume_states: BTreeSet::from([name.clone()]),
        })?;
        let settings = snapshot
            .settings
            .ok_or_else(|| Error::failure(NO_SETTINGS))?;
        let target = server.and_then(|server| snapshot.servers.remove(server));
        let row = snapshot.volumes.remove(name);
        let target_holds = target
            .as_ref()
            .and_then(|row| row.state.as_ref()?.output("instance_id"))
            .and_then(|instance| {
                snapshot.volumes.iter().find_map(|(other, held)| {
                    (held.record.instance.as_ref()?.as_str() == instance).then(|| other.clone())
                })
            });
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
        let lost = left.is_some() && found.is_some_and(|state| !state.holds_the_volume());
        let removed = lost && matches!(action, VolumeAction::Destroy { .. });
        if lost && !removed {
            return Err(Error::failure(format!(
                "{folder} holds a state of volume {name} without the volume, though 1Password's has it: it is not stored; {ASIDE}"
            )));
        }
        if removed {
            left = None;
        }
        let record = match left {
            Some(_) => dir
                .record()
                .map_err(|e| unreadable(&dir, e))?
                .or_else(|| row.as_ref().map(|r| r.record.clone())),
            None => row.as_ref().map(|r| r.record.clone()),
        };
        if left.is_some() && record.is_none() && !matches!(action, VolumeAction::New { .. }) {
            return Err(Error::failure(format!(
                "{folder} holds a state of volume {name} that neither 1Password nor the folder has a record for: {ASIDE}"
            )));
        }
        Ok(Held {
            region: settings.defaults.region,
            listed: row.is_some(),
            dir: Some(dir),
            record,
            left,
            removed,
            target,
            target_holds,
        })
    }

    fn volume_plan(&self, held: &Held, action: &VolumeAction) -> Result<Plan> {
        let name = action.name();
        let step = |account, verb, what: String| Step {
            account,
            verb,
            target: format!("{VOLUME}{what}"),
            undo: None,
            footnote: None,
        };
        let record_row = || step(Account::OnePassword, Verb::Record, name.to_string());
        let known = || {
            held.record
                .as_ref()
                .ok_or_else(|| Error::failure(format!("1Password holds no volume named {name}")))
        };
        let (title, rows) = match action {
            VolumeAction::New { size_gb, kind, .. } => {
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
                    vec![create, record_row()]
                };
                (format!("New volume {what}"), rows)
            }
            VolumeAction::Attach { server, .. } => {
                let record = known()?;
                let instance = self.target_instance(held, server)?;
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
                if let Some(other) = record.instance.as_ref().filter(|i| i.as_str() != instance) {
                    return Err(Error::failure(format!(
                        "volume {name} is attached to {}: it is freed when that server is destroyed",
                        holder(record, other.as_str())
                    )));
                }
                if let Some(other) = &held.target_holds {
                    return Err(Error::failure(format!(
                        "{server} already holds volume {other}: a server holds one volume"
                    )));
                }
                let attach = step(
                    Account::Vultr,
                    Verb::Change,
                    format!("{name} (attach to {server})"),
                );
                (
                    format!("Attach volume {name} to {server}"),
                    vec![attach, record_row()],
                )
            }
            VolumeAction::Grow { size_gb, .. } => {
                let from = known()?.size_gb;
                let what = format!("{name} ({from} GB to {size_gb} GB)");
                let rows = if *size_gb == from {
                    Vec::new()
                } else if *size_gb < from + LEAST_GROWTH_GB {
                    return Err(Error::failure(format!(
                        "volume {name} is {from} GB: a grow is at least {LEAST_GROWTH_GB} GB more (Vultr's rule), so {} GB or more",
                        from + LEAST_GROWTH_GB
                    )));
                } else {
                    vec![
                        step(Account::Vultr, Verb::Change, what.clone()),
                        record_row(),
                    ]
                };
                (format!("Grow volume {what}"), rows)
            }
            VolumeAction::Destroy { .. } => {
                let record = known()?;
                let what = format!("{name} ({} GB, {})", record.size_gb, kind_word(record.kind));
                let forget = step(Account::OnePassword, Verb::Remove, name.to_string());
                let rows = if held.removed {
                    vec![forget]
                } else if let Some(instance) = &record.instance {
                    return Err(Error::failure(format!(
                        "volume {name} is attached to {}: destroy that server first",
                        holder(record, instance.as_str())
                    )));
                } else {
                    vec![step(Account::Vultr, Verb::Remove, what.clone()), forget]
                };
                (format!("Remove volume {what}"), rows)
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
            _ => self.change_volume(lock, held, action, step, emit),
        }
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
                refuse_unasked(action, &tofu.plan_to_apply(Mode::Apply)?)?;
                self.apply_volume(&tofu, step, emit)
            }
            VolumeAction::Attach { server, .. } => {
                let mut record = held.record.clone().expect("an attach has a record");
                let read = tofu_of(held, &volume_of(name, &record, None))?;
                let state = self.refresh_volume(&read, held, &mut said);
                Self::told(step, &mut said, emit);
                let instance = self.target_instance(held, server)?.to_owned();
                let on = state?.output("attached_to").map(str::to_owned);
                if let Some(other) = on.as_ref().filter(|on| **on != instance) {
                    return Err(Error::failure(format!(
                        "volume {name} is attached to {}: it is freed when that server is destroyed",
                        holder(&record, other)
                    )));
                }
                record.instance =
                    Some(NonEmpty::try_from(instance.clone()).map_err(Error::failure)?);
                record.server = Some(server.clone());
                // A rerun after a kill, or the console, did the attach: only its record is left.
                if on.is_some() {
                    held.record = Some(record);
                    return Ok(());
                }
                let tofu = tofu_of(held, &volume_of(name, &record, Some(&instance)))?;
                let plan = tofu.plan_to_apply(Mode::Apply)?;
                refuse_unasked(action, &plan)?;
                if !attaches_only(tofu.planned_change(VOLUME_TYPE)?.as_ref(), &instance) {
                    return Err(Error::failure(format!(
                        "volume {name} changed at Vultr since it was read: its plan does more than attach it to {server}; nothing was applied: run this again"
                    )));
                }
                self.apply_recorded(&tofu, held, record, step, emit)
            }
            VolumeAction::Grow { size_gb, .. } => {
                let mut record = held.record.clone().expect("a grow has a record");
                let read = tofu_of(held, &volume_of(name, &record, None))?;
                let state = self.refresh_volume(&read, held, &mut said);
                Self::told(step, &mut said, emit);
                state?;
                record.size_gb = *size_gb;
                let tofu = tofu_of(held, &volume_of(name, &record, None))?;
                refuse_unasked(action, &tofu.plan_to_apply(Mode::Apply)?)?;
                self.apply_recorded(&tofu, held, record, step, emit)
            }
            VolumeAction::Destroy { .. } => {
                let record = held.record.clone().expect("a destroy has a record");
                let tofu = tofu_of(held, &volume_of(name, &record, None))?;
                let state = self.refresh_volume(&tofu, held, &mut said);
                Self::told(step, &mut said, emit);
                if let Some(instance) = state?.output("attached_to") {
                    return Err(Error::failure(format!(
                        "volume {name} is attached to {}: destroy that server first",
                        holder(&record, instance)
                    )));
                }
                refuse_unasked(action, &tofu.plan_to_apply(Mode::Destroy)?)?;
                if !removes_a_free_volume(tofu.planned_change(VOLUME_TYPE)?.as_ref()) {
                    return Err(Error::failure(format!(
                        "volume {name} is attached at Vultr since it was read: nothing was removed; destroy that server first"
                    )));
                }
                self.apply_volume(&tofu, step, emit)
            }
        }
    }

    // Rule 1: Vultr is read anew; what it said is kept in the folder only while it still lists
    // the volume.
    fn refresh_volume(
        &self,
        tofu: &Tofu,
        held: &Held,
        said: &mut Vec<String>,
    ) -> Result<StateFile> {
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
        let record = self.volume_record(held, action, &state)?;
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

    // The record of what Vultr said at the last refresh or apply: the disk's serial and the
    // instance from the state's outputs, the rest from the record (or the `storage new` asked).
    // The server's name is kept only while the instance is the one it was recorded with.
    fn volume_record(
        &self,
        held: &Held,
        action: &VolumeAction,
        state: &StateFile,
    ) -> Result<VolumeFile> {
        let name = action.name();
        let (region, size_gb, kind, known) = match (&held.record, action) {
            (Some(r), _) => (
                r.region.clone(),
                r.size_gb,
                r.kind,
                r.instance.clone().zip(r.server.clone()),
            ),
            (None, VolumeAction::New { size_gb, kind, .. }) => {
                (held.region.clone(), *size_gb, *kind, None)
            }
            (None, _) => unreachable!("prepare refuses a leftover without a record"),
        };
        let mount_id = state
            .output("mount_id")
            .ok_or_else(|| Error::failure(format!("the state of volume {name} has no mount_id")))?;
        let instance = state
            .output("attached_to")
            .map(|i| NonEmpty::try_from(i.to_owned()))
            .transpose()
            .map_err(Error::failure)?;
        let server = match (&instance, known) {
            (Some(on), Some((recorded, server))) if *on == recorded => Some(server),
            _ => None,
        };
        Ok(VolumeFile {
            region,
            size_gb,
            kind,
            mount_id: DiskSerial::try_from(mount_id.to_owned()).map_err(Error::failure)?,
            instance,
            server,
        })
    }
}
