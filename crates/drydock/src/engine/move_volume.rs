//! `storage move`: everything on a server's volume goes to another one, which takes its place at
//! `/data`, and the old one is taken off the server. The server does the move by itself (its half
//! is `drydock-server move`); this has it brought up to date, attaches the new volume, follows the
//! server to the end and detaches the old volume.
//!
//! What a later change has to keep:
//! - The server's record in 1Password names the volume at `/data` before the second one is attached,
//!   and names the new one only once the old one is off: that is how every other action, and the
//!   next run of a cut move, tells the two apart. It is a field that drydock 0.8.0 reads too.
//! - The old volume is detached only on the server's word, asked just before, that the new one is
//!   at `/data` and the old one is mounted nowhere.
//! - Every row finds out for itself what is already done, so a run cut anywhere is finished by the
//!   same command.

use std::thread;
use std::time::Instant;

use drydock_core::error::{Error, Result};
use drydock_core::moving::{
    MoveStage, MoveStatus, MoveStep, NOT_STARTED, Progress, refuses_the_volume,
};
use drydock_core::request::RequestStorage;
use drydock_core::types::{DiskSerial, NonEmpty, ServerName, VendorWord, VolumeName};

use super::app::rows::target_of;
use super::app::run::Course;
use super::event::{Ending, Event};
use super::plan::{Account, Plan, Step, VOLUME, Verb};
use super::toolchain::row;
use super::volume::VolumeAction;
use super::{Action, Engine, Prepared, Want};
use crate::model::{SeenVolume, VolumeFile};
use crate::remote::Remote;
use crate::server_request::request_of;
use crate::store::Write;
use crate::tofu::volume::kind_word;
use crate::vendor::Vendors;
use crate::workdir::Lock;

const GB: u64 = 1_000_000_000;

/// Refuses while a move of the server's `/data` has not ended. The server is asked only when
/// 1Password has a second volume on it. After a move that gave up, `data` is at `/data` as before,
/// and the second volume is nobody's business.
pub(super) fn refuse_in_a_move(
    remote: &Remote,
    data: Option<&RequestStorage>,
    beside: Option<&RequestStorage>,
) -> Result<()> {
    match (data, beside) {
        (Some(data), Some(_)) => refuse_unfinished(remote.move_status()?.as_ref(), &data.serial),
        _ => Ok(()),
    }
}

/// The same of what the server said, for the volume of the serial `data`, which 1Password has at
/// `/data`: a move that ended on the server still has its old volume to take off.
pub(super) fn refuse_unfinished(status: Option<&MoveStatus>, data: &DiskSerial) -> Result<()> {
    match status.and_then(|status| status.step.as_ref()) {
        Some(step)
            if !step.stage.ended()
                || (step.stage == MoveStage::Moved && step.from.serial == *data) =>
        {
            Err(Error::failure(unfinished(step)))
        }
        _ => Ok(()),
    }
}

fn unfinished(step: &MoveStep) -> String {
    let (from, to) = (&step.from.volume, &step.to.volume);
    format!(
        "the move of /data from volume {from} to {to} has not ended: drydock storage move {from} {to} finishes it"
    )
}

// Everything a move holds from its start to its end.
struct Moving<'l> {
    p: Prepared<'l>,
    server: ServerName,
    // The server's machine at Vultr.
    instance: NonEmpty,
    old: RequestStorage,
    new: RequestStorage,
    old_record: VolumeFile,
    new_size_gb: u32,
    // An earlier run took the old volume off and recorded it: only the server's record is left.
    only_the_record: bool,
}

impl Moving<'_> {
    fn is_ours(&self, step: &MoveStep) -> bool {
        step.from == self.old && step.to == self.new
    }
}

struct Rows {
    // The rows of the new volume's attach and of the wait for the old one, as their own plans
    // have them.
    attach: Vec<Step>,
    free: Vec<Step>,
    plan: Plan,
}

impl<'a> Engine<'a> {
    pub(super) fn move_plan(
        &self,
        lock: &Lock,
        old: &VolumeName,
        new: &VolumeName,
    ) -> Result<Plan> {
        let m = self.prepare_move(lock, old, new)?;
        Ok(self.move_rows(lock, &m)?.plan)
    }

    // Reads 1Password and the folders, and refuses what cannot work.
    fn prepare_move<'l>(
        &self,
        lock: &'l Lock,
        old: &VolumeName,
        new: &VolumeName,
    ) -> Result<Moving<'l>> {
        if old == new {
            return Err(Error::failure(
                "a move needs two volumes, not the same twice",
            ));
        }
        let mut snapshot = self.store.load(&Want::default())?;
        let mut record_of = |name: &VolumeName| {
            (snapshot.volumes.remove(name))
                .map(|row| row.record)
                .ok_or_else(|| Error::failure(format!("1Password holds no volume named {name}")))
        };
        let (old_record, new_record) = (record_of(old)?, record_of(new)?);
        let (instance, server, only_the_record) = match (&old_record.instance, &old_record.server) {
            (Some(instance), Some(server)) => (instance, server, false),
            (Some(instance), None) => {
                return Err(Error::failure(format!(
                    "volume {old} is on instance {instance}, which no server of drydock's holds"
                )));
            }
            (None, _) => {
                let (Some(instance), Some(server)) = (&new_record.instance, &new_record.server)
                else {
                    return Err(Error::failure(format!(
                        "volume {old} is on no server: there is no /data to move from it"
                    )));
                };
                let named = (snapshot.servers.get(server))
                    .and_then(|row| row.record.volume.as_ref())
                    .is_some_and(|seen| seen.name == *old && seen.instance == *instance);
                if !named {
                    return Err(Error::failure(format!(
                        "volume {old} is on no server, and volume {new} is on {server}: nothing is left to move"
                    )));
                }
                (instance, server, true)
            }
        };
        let action = Action::Update {
            name: server.clone(),
        };
        let p = self.prepare(lock, &action)?;
        if p.left.is_some() {
            return Err(Error::failure(format!(
                "an earlier run left a newer state of {server} than 1Password holds: run drydock server update {server} to store it, then run this again"
            )));
        }
        let storage = |name: &VolumeName, record: &VolumeFile| RequestStorage {
            volume: name.clone(),
            serial: record.mount_id.clone(),
        };
        let at_data = p.storage.as_ref().map(|s| &s.volume);
        if !only_the_record {
            match at_data {
                None => {
                    return Err(Error::failure(format!(
                        "volume {old} is not on the machine that {server} has now"
                    )));
                }
                Some(data) if data != old => {
                    return Err(Error::failure(format!(
                        "volume {data} is at /data of {server}, not volume {old}"
                    )));
                }
                Some(_) => {}
            }
            if let Some(other) = p.beside.as_ref().filter(|s| s.volume != *new) {
                let other = &other.volume;
                return Err(Error::failure(format!(
                    "volume {other} is on {server} too, from an earlier move or from Vultr's console: finish a move to it with drydock storage move {old} {other}, or, when that move was refused, take volume {other} off in Vultr's console and run drydock storage destroy {other}"
                )));
            }
            // Whatever Vultr says of it now: what was written to it there is still on it.
            if let (Some(on), Some(holder)) = (&new_record.instance, new_record.holder())
                && *on != *instance
            {
                return Err(Error::failure(format!(
                    "1Password has volume {new} on {holder}, not free: a move needs a new volume that was on no server, from drydock storage new"
                )));
            }
            if let Some(before) = new_record.was_on() {
                return Err(Error::failure(format!(
                    "volume {new} was on {before} before and is not empty: a move needs a new volume, from drydock storage new"
                )));
            }
        }
        Ok(Moving {
            server: server.clone(),
            instance: instance.clone(),
            old: storage(old, &old_record),
            new: storage(new, &new_record),
            new_size_gb: new_record.size_gb,
            old_record,
            only_the_record,
            p,
        })
    }

    fn move_rows(&self, lock: &Lock, m: &Moving) -> Result<Rows> {
        let (server, old, new) = (&m.server, &m.old.volume, &m.new.volume);
        let at_data = |volume: &VolumeName| {
            row(
                Account::OnePassword,
                Verb::Record,
                format!("server: {server} (/data is volume {volume})"),
            )
        };
        let title = format!("Move /data of {server} from volume {old} to volume {new}");
        if m.only_the_record {
            return Ok(Rows {
                attach: Vec::new(),
                free: Vec::new(),
                plan: Plan {
                    title,
                    steps: vec![at_data(new)],
                },
            });
        }
        let attach = VolumeAction::Attach {
            name: new.clone(),
            server: server.clone(),
        };
        let mut attach = self.volume_plan_beside(lock, &attach, Some(old))?.steps;
        attach.retain(|step| !step.mounts_a_volume());
        let free = VolumeAction::Free { name: old.clone() };
        let free = self.volume_plan_under(lock, &free)?.steps;
        let noted = |step: Step, footnote: String| Step {
            footnote: Some(footnote),
            ..step
        };
        let mut steps = vec![
            row(
                Account::Server,
                Verb::Change,
                format!("setup: drydock's own, and whether volume {new} has room"),
            )
            .on(server),
            at_data(old),
        ];
        steps.extend(attach.iter().map(|step| match step.account {
            Account::Vultr => noted(
                step.clone(),
                format!("volume {new} has to be empty: one that was used before is refused"),
            ),
            _ => step.clone(),
        }));
        steps.push(noted(
            row(
                Account::Server,
                Verb::Change,
                format!("/data: from volume {old} to volume {new}"),
            )
            .on(server),
            "the apps run on during a first copy. Then they are stopped, and stay down until the rest is copied, both volumes are compared and the new one is at /data: the more data, the longer. After that only what starts with the server runs again".to_owned(),
        ));
        steps.push(noted(
            row(
                Account::Vultr,
                Verb::Change,
                format!("{VOLUME}{old} (detach from {server})"),
            ),
            format!(
                "volume {old} keeps its data as it is at the switch, and goes on costing money until drydock storage destroy {old}"
            ),
        ));
        steps.extend(free.iter().cloned());
        steps.push(at_data(new));
        Ok(Rows {
            attach,
            free,
            plan: Plan { title, steps },
        })
    }

    pub(super) fn run_move(
        &self,
        lock: &Lock,
        old: &VolumeName,
        new: &VolumeName,
        shown: &Plan,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> Result<Ending> {
        let mut m = self.prepare_move(lock, old, new)?;
        let rows = self.move_rows(lock, &m)?;
        if rows.plan != *shown {
            return Err(Error::failure(
                "the plan changed since it was shown: run the same command again",
            ));
        }
        let mut c = Course::new(emit, stop);
        let mut notes = Vec::new();
        self.move_parts(lock, &mut m, &rows, &mut notes, &mut c, stop);
        for message in notes {
            c.emit(Event::Note { message });
        }
        Ok(c.finish())
    }

    fn move_parts(
        &self,
        lock: &Lock,
        m: &mut Moving,
        rows: &Rows,
        notes: &mut Vec<String>,
        c: &mut Course,
        stop: &dyn Fn() -> bool,
    ) {
        let last = rows.plan.steps.len() - 1;
        let (old, new) = (m.old.volume.clone(), m.new.volume.clone());
        if !m.only_the_record {
            if !c.asked() || !self.set_up_for_the_move(m, 0, c) || !c.asked() {
                return;
            }
            if !c.step(1, || self.record_at_data(m, &old)) {
                return;
            }
            let attach = VolumeAction::Attach {
                name: new.clone(),
                server: m.server.clone(),
            };
            let mut at = 2;
            self.rows_of(lock, &attach, Some(&old), &rows.attach, at, c, stop);
            at += rows.attach.len();
            if !c.asked() {
                return;
            }
            let Some(step) = self.follow_the_move(m, at, notes, c) else {
                return;
            };
            notes.extend(left_down(m, &step));
            at += 1;
            let mut lost = false;
            if c.asked() && c.step(at, || self.detach(lock, m)) {
                let free = VolumeAction::Free { name: old.clone() };
                lost = self.rows_of(lock, &free, None, &rows.free, at + 1, c, stop);
            }
            if !c.asked() {
                notes.push(format!(
                    "the data is on volume {new} and the apps run on it, but the move has not ended: run the same command again to take volume {old} off {} and record it",
                    m.server
                ));
                return;
            }
            if lost {
                notes.push(format!(
                    "Vultr no longer has volume {old}: delete its item in 1Password"
                ));
            }
        }
        if !c.asked() || !c.step(last, || self.record_at_data(m, &new)) {
            return;
        }
        // The run that saw the move end was cut before it could say this. It is for naming only, so
        // a server that does not answer is no failure.
        if m.only_the_record {
            let step = (self.admin_login(&m.p, &m.server))
                .and_then(|login| Remote::new(&login).move_status())
                .ok()
                .flatten()
                .and_then(|status| status.step)
                .filter(|step| m.is_ours(step));
            notes.extend(step.iter().flat_map(|step| left_down(m, step)));
        }
        let (size, kind) = (m.old_record.size_gb, kind_word(m.old_record.kind));
        if notes
            .iter()
            .all(|note| !note.starts_with("Vultr no longer"))
        {
            notes.push(format!(
                "Kept: volume {old} ({size} GB, {kind}), now free, with its data as it was at the switch. It goes on costing money until drydock storage destroy {old} deletes it and all data on it."
            ));
        }
    }

    // Runs a volume's own rows as part of the move; true when Vultr no longer lists the volume.
    #[allow(clippy::too_many_arguments)]
    fn rows_of(
        &self,
        lock: &Lock,
        action: &VolumeAction,
        beside: Option<&VolumeName>,
        rows: &[Step],
        first: usize,
        c: &mut Course,
        stop: &dyn Fn() -> bool,
    ) -> bool {
        let mut emit = |event| c.emit(event);
        match self.volume_steps_beside(lock, action, beside, rows, first, &mut emit, stop) {
            Ok((ending, lost)) => {
                c.ended(ending);
                lost
            }
            Err(e) => {
                c.start(first);
                c.fail(first, e.message);
                false
            }
        }
    }

    // The server's record says which of its volumes is `/data`.
    fn record_at_data(&self, m: &mut Moving, volume: &VolumeName) -> Result<()> {
        let seen = Some(SeenVolume {
            name: volume.clone(),
            instance: m.instance.clone(),
        });
        if m.p.record.volume == seen {
            return Ok(());
        }
        m.p.record.volume = seen;
        self.store.write(Write {
            server: m.server.clone(),
            record: m.p.record.clone(),
            state: None,
        })
    }

    // This drydock's own setup on the server, whose program does the move, and whether what
    // `/data` holds fits on the new volume, before that one is attached. Nothing is left to do on
    // a server that is in this move already. False when the row failed.
    fn set_up_for_the_move(&self, m: &Moving, at: usize, c: &mut Course) -> bool {
        c.start(at);
        match self.try_to_set_up(m, at, c) {
            Ok(()) => {
                c.emit(Event::StepDone { step: at });
                true
            }
            Err(e) => {
                c.fail(at, e.message);
                false
            }
        }
    }

    fn try_to_set_up(&self, m: &Moving, at: usize, c: &mut Course) -> Result<()> {
        let (server, new) = (&m.server, &m.new.volume);
        let login = self.admin_login(&m.p, server)?;
        let remote = Remote::new(&login);
        let mut status = remote.move_status()?;
        // An older drydock may have put its program there since the move began, which knows of none.
        if status.is_none() {
            remote.install_if_missing()?;
            status = remote.move_status()?;
        }
        if let Some(step) = status.and_then(|status| status.step) {
            let ours = m.is_ours(&step);
            if ours && step.stage != MoveStage::Failed {
                c.emit(Event::Output {
                    step: at,
                    line: format!("{server} is in this move since an earlier run"),
                });
                return Ok(());
            }
            if !step.stage.ended() {
                return Err(Error::failure(unfinished(&step)));
            }
            if step.stage == MoveStage::Moved && step.from.serial == m.new.serial {
                return Err(Error::failure(format!(
                    "volume {new} still has the data that was moved from it to volume {}: a move needs a new volume, from drydock storage new",
                    step.to.volume
                )));
            }
        }
        remote.install_if_missing()?;
        let mut request = request_of(&m.p.record, Some(m.old.clone()));
        let outcome = self.apply_whole(&remote, server, &mut request)?;
        c.tell_the_server(&outcome, server, at);
        if let Some(failure) = outcome.failed {
            let what = target_of(&failure.step, failure.app.as_ref());
            return Err(Error::failure(format!("{what}: {}", failure.message)));
        }
        let needs = (remote.move_status()?)
            .and_then(|status| status.needs)
            .ok_or_else(|| {
                Error::failure(format!(
                    "{server} does not say how much /data holds: run the same command again"
                ))
            })?;
        // A GB of the least size it can mean, so that a volume that passes has the room.
        if needs > u64::from(m.new_size_gb) * GB {
            return Err(Error::failure(format!(
                "what /data of {server} holds needs a volume of {} GB or more, and volume {new} has {} GB: nothing was changed at Vultr; grow it with drydock storage grow {new}, or make a larger one with drydock storage new",
                needs.div_ceil(GB),
                m.new_size_gb
            )));
        }
        Ok(())
    }

    // Has the server move, unless it already does, and follows it to its end, which it reaches
    // without this Mac. The move as it ended; `None` when that was not seen or it gave up: the row
    // says why, and `notes` what the try left down.
    fn follow_the_move(
        &self,
        m: &Moving,
        at: usize,
        notes: &mut Vec<String>,
        c: &mut Course,
    ) -> Option<MoveStep> {
        let (server, new) = (&m.server, &m.new.volume);
        c.start(at);
        let mut login = None;
        let mut heard = Instant::now();
        let mut silent = false;
        // This run asked for the move, or found it under way: an end it sees is this one's.
        let mut begun = false;
        let mut told: Option<(MoveStage, Option<u64>)> = None;
        let mut why = None;
        loop {
            // The key stays in the agent for `app_window` only, and a move may take longer.
            let (current, _) = match login.take() {
                Some((held, since)) if Instant::now() - since < self.app_window / 2 => {
                    login.insert((held, since))
                }
                _ => match self.admin_login(&m.p, server) {
                    Ok(new) => login.insert((new, Instant::now())),
                    Err(e) => {
                        c.fail(at, e.message);
                        return None;
                    }
                },
            };
            let remote = Remote::new(current);
            let answer = remote.move_status();
            let mut waiting_for = None;
            match answer {
                Ok(None) => {
                    c.fail(at, format!("{server} does not say how its move goes: it runs another drydock-server; run the same command again"));
                    return None;
                }
                Ok(Some(status)) => {
                    silent = false;
                    let step = status.step.filter(|step| m.is_ours(step));
                    match step {
                        Some(step) if !step.stage.ended() => {
                            (heard, begun) = (Instant::now(), true);
                            let percent = status.progress.as_ref().map(percent);
                            if told != Some((step.stage, percent)) {
                                if told.is_none_or(|(stage, _)| stage != step.stage) {
                                    c.emit(Event::Output {
                                        step: at,
                                        line: words(step.stage, new),
                                    });
                                }
                                if let Some(progress) = &status.progress {
                                    c.emit(Event::Output {
                                        step: at,
                                        line: how_far(step.stage, progress),
                                    });
                                }
                                told = Some((step.stage, percent));
                            }
                            // After the switch it is what the server is still trying to get past.
                            if step.why != why {
                                if let Some(line) = &step.why {
                                    c.emit(Event::Output {
                                        step: at,
                                        line: line.clone(),
                                    });
                                }
                                why = step.why;
                            }
                        }
                        Some(step) if step.stage == MoveStage::Moved => {
                            if status.old_may_leave {
                                c.emit(Event::StepDone { step: at });
                                return Some(step);
                            }
                            waiting_for = Some(format!(
                                "the data is on volume {new}, but {server} still uses volume {}: run the same command again",
                                m.old.volume
                            ));
                        }
                        Some(step) if begun => {
                            notes.extend(left_down(m, &step));
                            let why = step.why.unwrap_or_else(|| "the move gave up".to_owned());
                            c.fail(at, self.given_up(m, &why));
                            return None;
                        }
                        earlier => match remote.start_move(&m.old, &m.new) {
                            // Whether the server heard it is open, and asking again is safe.
                            Ok(heard_it) => begun = heard_it,
                            Err(e) => {
                                notes.extend(earlier.iter().flat_map(|step| left_down(m, step)));
                                c.fail(at, self.given_up(m, &e.message));
                                return None;
                            }
                        },
                    }
                }
                Err(e) => {
                    if !silent {
                        silent = true;
                        c.emit(Event::Output {
                            step: at,
                            line: format!("{server} does not answer: it goes on by itself, and drydock logs in again"),
                        });
                    }
                    waiting_for = Some(format!(
                        "{}\n{server} did not answer again in time. A move that has begun goes on by itself: run the same command again",
                        e.message
                    ));
                }
            }
            if let Some(message) = waiting_for
                && heard.elapsed() >= self.update_window
            {
                c.fail(at, message);
                return None;
            }
            if c.stopped() {
                c.emit(Event::Note {
                    message: format!(
                        "stopped while {server} moves its data: it goes on by itself, and the same command follows it to its end"
                    ),
                });
                return None;
            }
            thread::sleep(self.update_pause);
        }
    }

    // What to do after a move that ended before the switch.
    fn given_up(&self, m: &Moving, why: &str) -> String {
        let (server, old, new) = (&m.server, &m.old.volume, &m.new.volume);
        if why.contains(NOT_STARTED) {
            return format!(
                "{why}\nThe data is on volume {old} as before, but not every app runs again. To start them: drydock server restart {server}. Then run the same command again"
            );
        }
        let as_before = format!("The apps run on volume {old} as before");
        if refuses_the_volume(why) {
            format!(
                "{why}\n{as_before}, and nothing on it was changed. Volume {new} is still attached to {server}, and no move can use it. To get rid of it: take it off {server} in Vultr's console (drydock has not seen whether that restarts the server), then run drydock storage destroy {new}, and make another one with drydock storage new"
            )
        } else {
            format!("{why}\n{as_before}: put that right, then run the same command again")
        }
    }

    // Takes the old volume off the server's machine, after the server said that it may leave and
    // Vultr that it is there. A run cut after the call finds it free.
    fn detach(&self, lock: &Lock, m: &Moving) -> Result<()> {
        let (server, old) = (&m.server, &m.old.volume);
        let login = self.admin_login(&m.p, server)?;
        let may_leave = Remote::new(&login).move_status()?.is_some_and(|status| {
            status.old_may_leave && status.step.is_some_and(|step| m.is_ours(&step))
        });
        if !may_leave {
            return Err(Error::failure(format!(
                "{server} does not say that volume {} is at /data and volume {old} mounted nowhere: nothing was detached; run the same command again",
                m.new.volume
            )));
        }
        let held = self.prepare_volume(lock, &VolumeAction::Free { name: old.clone() }, None)?;
        let id = (held.state()?)
            .and_then(|state| state.output("id").map(str::to_owned))
            .and_then(|id| VendorWord::try_from(id).ok())
            .ok_or_else(|| {
                Error::failure(format!("the state of volume {old} does not have its id"))
            })?;
        let key = self.item.field("vultr api key")?;
        let vendors = Vendors::new(self.runner);
        match vendors.vultr_volume_is_on(key, &id)?.as_deref() {
            // Free already, or gone: the wait that follows reads it anew.
            None | Some("") => Ok(()),
            Some(on) if on == m.instance.as_str() => vendors.vultr_detach(key, &id),
            Some(other) => Err(Error::failure(format!(
                "Vultr shows volume {old} on instance {other}, not on the machine of {server}: nothing was detached"
            ))),
        }
    }
}

// The containers that ran before the move and did not come back after it, or after a try that gave
// up, in words.
fn left_down(m: &Moving, step: &MoveStep) -> Vec<String> {
    (step.not_back.iter())
        .map(|container| {
            format!(
                "{}: container {} ran before the move and did not run again after it: nothing on {} starts it by itself",
                container.app, container.name, m.server
            )
        })
        .collect()
}

fn percent(progress: &Progress) -> u64 {
    (progress.done * 100)
        .checked_div(progress.of)
        .unwrap_or(100)
}

fn how_far(stage: MoveStage, progress: &Progress) -> String {
    let gb = |bytes: u64| bytes as f64 / GB as f64;
    let did = match stage {
        MoveStage::Comparing => "compared",
        _ => "copied",
    };
    format!(
        "{did} {:.1} of {:.1} GB ({}%)",
        gb(progress.done),
        gb(progress.of),
        percent(progress)
    )
}

fn words(stage: MoveStage, new: &VolumeName) -> String {
    match stage {
        MoveStage::Preparing => format!("looks at volume {new}"),
        MoveStage::Formatting => format!("formats volume {new}"),
        MoveStage::Copying => "copies while the apps run".to_owned(),
        MoveStage::Stopping => "stops the apps: they are down from here".to_owned(),
        MoveStage::LastCopy => "copies what changed since".to_owned(),
        MoveStage::Comparing => "compares both volumes".to_owned(),
        MoveStage::Switching => format!("puts volume {new} at /data"),
        MoveStage::Starting => format!("starts the apps on volume {new}"),
        MoveStage::Moved | MoveStage::Failed => "ended".to_owned(),
    }
}
