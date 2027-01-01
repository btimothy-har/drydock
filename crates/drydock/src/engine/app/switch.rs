//! What is particular to giving an app that stays on its server other addresses: the order that
//! keeps the record from claiming less than what can be reached, wherever a run is cut.
//!
//! An address that goes on is in the record before it is made, and one that goes off leaves the
//! record only once it is down. So a cut switch leaves a record that names both, and the same
//! action again finds in OpenTofu's state and on the server what is left to do.
//!
//! A public host that goes off is taken down first of all, by an apply of its own that deletes its
//! DNS record and nothing else. Until then nothing about it has changed, and from then on the
//! missing record tells every other action that the host is to stay down (`leave_others_down`).
//! Were the connector stopped or the route changed first, a cut would leave a host that is down
//! and looks up, and the next action on another app would bring it back. An entry holds one public
//! host, so for another domain the record names the new one only then. What is left is planned
//! again and applied.
//!
//! ASSUMPTION: Cloudflare stops answering at a host once the API has deleted its proxied record,
//! whatever route of the tunnel still names it; it was not seen on a real account. That route goes
//! with the second apply.

use drydock_core::error::{Error, Result};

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
// public hosts it is the old one, until that is down.
pub(super) fn on_the_way(entry: &App, wanted: &App) -> App {
    App {
        private: wanted.private.clone().or_else(|| entry.private.clone()),
        public: entry.public.clone().or_else(|| wanted.public.clone()),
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

impl Engine<'_> {
    // The public host that goes off, alone; the connector's stop (a row only when the last public
    // app's address goes); then the apply of the rest. Whether the run goes on.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn switch_addresses<'l>(
        &self,
        lock: &'l Lock,
        held: &mut Prepared<'l>,
        job: &Job,
        wanted: &App,
        tofu: Tofu,
        action: &Action,
        remote: &Remote,
        built: &Built,
        c: &mut Course,
    ) -> bool {
        let old = (held.record.apps.get(job.app)).and_then(|entry| entry.public.clone());
        let goes = old.filter(|host| wanted.public.as_ref() != Some(host));
        let Some(old) = goes.filter(|_| !built.apply.is_empty()) else {
            return self.take_down_addresses(held, &tofu, action, remote, built, c);
        };
        let old = record_addr(&old);
        let up = built.changes.resources.iter().any(|r| r.addr == old);
        if up {
            let at = built.host_down.unwrap_or(built.apply.start);
            c.start(at);
            if let Err(e) = self.take_down_alone(held, &tofu, action, &old, at, c) {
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
        if !self.stop_the_connector_first(remote, built, c) {
            return false;
        }
        let at = built.apply.start;
        c.start(at);
        let recorded = match wanted.public {
            Some(_) => self.record_host(held, job, wanted),
            None => Ok(()),
        };
        let rest = recorded.and_then(|()| match up {
            true => self.plan_the_rest(lock, held, job, wanted, action, built),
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

    // Deletes the DNS record at `old` and nothing else, and stores the state.
    fn take_down_alone(
        &self,
        held: &mut Prepared,
        tofu: &Tofu,
        action: &Action,
        old: &str,
        at: usize,
        c: &mut Course,
    ) -> Result<()> {
        let part = tofu.plan_to_delete(old)?;
        if !matches!(&part.resources[..], [only] if only.addr == old) {
            return Err(not_as_shown());
        }
        self.apply(held, tofu, action, false, at, &mut |event| c.emit(event))
    }

    // The record names the new host once the old one is down.
    fn record_host(&self, held: &mut Prepared, job: &Job, wanted: &App) -> Result<()> {
        let entry = App {
            public: wanted.public.clone(),
            ..held.record.apps[job.app].clone()
        };
        self.write_entry(held, job, Some(entry))
    }

    // The first apply ended the folder and moved the state on, so both are read again, and what is
    // left is planned and checked as the whole was. `None` when nothing is left.
    fn plan_the_rest<'l>(
        &self,
        lock: &'l Lock,
        held: &mut Prepared<'l>,
        job: &Job,
        wanted: &App,
        action: &Action,
        built: &Built,
    ) -> Result<Option<Tofu<'_>>> {
        if let Some(dir) = held.dir.take() {
            dir.release()?;
        }
        *held = self.prepare(lock, action)?;
        let mut after = held.record.apps.clone();
        after.insert(job.app.clone(), wanted.clone());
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
