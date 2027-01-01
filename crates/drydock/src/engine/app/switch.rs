//! How the addresses of an app that is on its server change, when it is given others and when it is
//! removed: the order that keeps the record from claiming less than what can be reached, wherever
//! a run is cut.
//!
//! An address that goes on is in the record before it is made, and one that goes off leaves the
//! record only once it is down: a remove takes the whole entry out last (`remove.rs`). So a cut run
//! leaves a record that names both, and the same action again finds in OpenTofu's state and on the
//! server what is left to do.
//!
//! A public host that goes off is taken down first of all, by an apply of its own that deletes its
//! DNS record and nothing else. Until then nothing about it has changed, and from then on the
//! missing record tells every other action that the host is to stay down (`leave_others_down`).
//! Were the connector stopped or the route changed first, a cut would leave a host that is down
//! and looks up, and the next action on another app would bring it back. The record holds one
//! public host for each address, so for another domain it names the new one only then. What is left
//! is planned again and applied.
//!
//! An app's services (`App::services`) are addresses like its own, and all hosts that go off in one
//! switch, or with the app, go down in that one first apply.
//!
//! ASSUMPTION: Cloudflare stops answering at a host once the API has deleted its proxied record,
//! whatever route of the tunnel still names it; it was not seen on a real account. That route goes
//! with the second apply.

use drydock_core::error::{Error, Result};
use drydock_core::types::Hostname;

use super::Job;
use super::rows::{Built, with_addresses};
use super::run::{Course, end_the_address_rows};
use crate::engine::event::Event;
use crate::engine::{Action, Engine, Prepared};
use crate::model::App;
use crate::remote::Remote;
use crate::tofu::address::record_addr;
use crate::tofu::{Summary, Tofu};
use crate::workdir::Lock;

// The entry while the switch is under way: with what goes on, and still with what goes off. Of two
// public hosts of an address it is the old one, until that is down.
pub(super) fn on_the_way(entry: &App, wanted: &App) -> App {
    let mut services = entry.services.clone();
    for (label, wanted) in &wanted.services {
        (services.entry(label.clone()))
            .and_modify(|held| {
                held.private = wanted.private.clone().or(held.private.take());
                held.public = held.public.take().or_else(|| wanted.public.clone());
            })
            .or_insert_with(|| wanted.clone());
    }
    App {
        private: wanted.private.clone().or_else(|| entry.private.clone()),
        public: entry.public.clone().or_else(|| wanted.public.clone()),
        services,
        ..entry.clone()
    }
}

// Whether every change of `part` is one of `shown`, the plan a person said yes to.
fn is_within(part: &Summary, shown: &Summary) -> bool {
    part.resources.iter().all(|r| shown.resources.contains(r))
}

fn not_as_shown() -> Error {
    Error::failure(
        "OpenTofu now plans more than was shown, so the rest was not done: run the same again",
    )
}

// The DNS records of the app's public hosts that the action takes off: those that the app's entry
// names and what is wanted of it does not.
pub(super) fn records_that_go(entry: Option<&App>, wanted: Option<&App>) -> Vec<String> {
    let stays: Vec<&Hostname> = wanted.into_iter().flat_map(App::hosts).collect();
    (entry.into_iter().flat_map(App::hosts))
        .filter(|host| !stays.contains(host))
        .map(record_addr)
        .collect()
}

impl Engine<'_> {
    // The public hosts that go off, alone; the connector's stop (a row only when the last public
    // app's address goes); then the apply of the rest. Each is done only when there is something
    // to do and the step before it was done, and is followed by the ask. Whether the run goes on.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn move_addresses<'l>(
        &self,
        lock: &'l Lock,
        held: &mut Prepared<'l>,
        job: &Job,
        tofu: Tofu,
        action: &Action,
        remote: &Remote,
        built: &Built,
        c: &mut Course,
    ) -> bool {
        let up = !built.goes_first.is_empty();
        if up {
            let at = built.host_down.unwrap_or(built.apply.start);
            c.start(at);
            if let Err(e) = self.take_down_alone(held, &tofu, action, &built.goes_first, at, c) {
                c.fail(at, e.message);
                return false;
            }
            if built.host_down.is_some() {
                c.emit(Event::StepDone { step: at });
                if !c.asked() {
                    return false;
                }
            }
        }
        if let Some(at) = built.connector {
            c.step(at, || {
                remote.stop_tunnel_held(self.connector_window).map(drop)
            });
            if !c.asked() {
                return false;
            }
        }
        if built.apply.is_empty() {
            return true;
        }
        let at = built.apply.start;
        c.start(at);
        let rest = self.record_host(held, job).and_then(|()| match up {
            true => self.plan_the_rest(lock, held, job, action, built),
            false => Ok(Some(tofu)),
        });
        match rest {
            Ok(Some(rest)) => self.apply_address(held, &rest, action, built, c) && c.asked(),
            Ok(None) => {
                end_the_address_rows(built, c);
                c.asked()
            }
            Err(e) => {
                c.fail(at, e.message);
                false
            }
        }
    }

    // Deletes the DNS records `gone` and nothing else, and stores the state.
    fn take_down_alone(
        &self,
        held: &mut Prepared,
        tofu: &Tofu,
        action: &Action,
        gone: &[String],
        at: usize,
        c: &mut Course,
    ) -> Result<()> {
        let targets: Vec<&str> = gone.iter().map(String::as_str).collect();
        let part = tofu.plan_to_delete(&targets)?;
        let all = part.resources.len() == gone.len();
        if !all || !part.resources.iter().all(|r| gone.contains(&r.addr)) {
            return Err(not_as_shown());
        }
        self.apply(held, tofu, action, false, at, &mut |event| c.emit(event))
    }

    // The record names a switch's new hosts once the old ones are down.
    fn record_host(&self, held: &mut Prepared, job: &Job) -> Result<()> {
        let Some(wanted) = job.wanted() else {
            return Ok(());
        };
        let held_now = &held.record.apps[job.app];
        let mut entry = held_now.clone();
        entry.public = wanted.public.clone().or(entry.public);
        for (label, service) in &mut entry.services {
            let host = (wanted.services.get(label)).and_then(|wanted| wanted.public.clone());
            service.public = host.or(service.public.take());
        }
        if entry == *held_now {
            return Ok(());
        }
        self.write_entry(held, job, Some(entry))
    }

    // The first apply ended the folder and moved the state on, so both are read again, and what is
    // left is planned and checked as the whole was. `None` when nothing is left.
    fn plan_the_rest<'l>(
        &self,
        lock: &'l Lock,
        held: &mut Prepared<'l>,
        job: &Job,
        action: &Action,
        built: &Built,
    ) -> Result<Option<Tofu<'_>>> {
        if let Some(dir) = held.dir.take() {
            dir.release()?;
        }
        *held = self.prepare(lock, action)?;
        let mut after = held.record.apps.clone();
        match job.wanted() {
            Some(wanted) => after.insert(job.app.clone(), wanted.clone()),
            None => after.remove(job.app),
        };
        let (tofu, left, _) = self.check_addresses(lock, held, job, &after, true)?;
        if held.left.is_some() || !is_within(&left, &built.changes) {
            return Err(not_as_shown());
        }
        Ok((!left.is_empty()).then_some(tofu))
    }

    // What the switch turned off leaves the record, once every step before was done.
    pub(super) fn record_the_switch(
        &self,
        held: &mut Prepared,
        job: &Job,
        wanted: &App,
        c: &Course,
    ) -> Result<()> {
        let entry = &held.record.apps[job.app];
        let switched = with_addresses(entry, wanted);
        if !c.go_on() || *entry == switched {
            return Ok(());
        }
        self.write_entry(held, job, Some(switched))
    }
}
