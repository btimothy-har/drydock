//! `Restart`: the machine is started again, on a yes of its own, and drydock waits until it answers
//! after the new start. It is refused while the server updates itself or another run holds its
//! lock.

use std::thread;
use std::time::Instant;

use drydock_core::error::{Error, Result};

use super::app::run::{Course, refuse_unless_shown};
use super::event::{Ending, Event};
use super::move_volume::refuse_in_a_move;
use super::plan::{Account, Plan, Step, Verb};
use super::toolchain::row;
use super::update::{refuse_while_updating, restart_due};
use super::{Action, Engine, Prepared};
use crate::remote::Remote;

impl Engine<'_> {
    pub(super) fn restart_plan(&self, p: &Prepared, action: &Action) -> Result<Plan> {
        let name = action.name();
        let login = self.admin_login(p, name)?;
        let remote = Remote::new(&login);
        refuse_in_a_move(&remote, p.storage.as_ref(), p.beside.as_ref())?;
        let status = remote.system_status()?;
        refuse_while_updating(name, status.as_ref())?;
        let asked = status.map_or(Vec::new(), |status| status.restart.packages);
        let restart = Step {
            footnote: (!asked.is_empty()).then(|| format!("asked for by {}", asked.join(", "))),
            ..row(
                Account::Server,
                Verb::Restart,
                "the machine: its apps go down for a moment".to_owned(),
            )
        };
        let answer = row(
            Account::Server,
            Verb::Wait,
            "answers after its start".to_owned(),
        );
        Ok(Plan {
            title: format!("Restart server {name}"),
            steps: vec![restart, answer],
        })
    }

    pub(super) fn run_restart(
        &self,
        action: &Action,
        shown: &Plan,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> Result<Ending> {
        emit(Event::Preparing);
        let name = action.name();
        let lock = self.workdir.lock()?;
        let p = self.prepare(&lock, action)?;
        refuse_unless_shown(&p, Some(&self.restart_plan(&p, action)?), shown)?;
        let login = self.admin_login(&p, name)?;
        let remote = Remote::new(&login);
        let before = remote.boot_id()?;
        let mut c = Course::new(emit, stop);
        // A stop after the restart was sent ends the wait, not the restart.
        if c.asked() && c.step(0, || remote.restart()) && c.asked() {
            c.step(1, || self.wait_for_a_new_start(&remote, &before, stop));
            let status = remote.system_status().ok().flatten();
            if let Some(message) = status.and_then(|status| restart_due(name, &status)) {
                c.emit(Event::Note { message });
            }
        }
        Ok(c.finish())
    }

    fn wait_for_a_new_start(
        &self,
        remote: &Remote,
        before: &str,
        stop: &dyn Fn() -> bool,
    ) -> Result<()> {
        let end = Instant::now() + self.join_window;
        loop {
            let look = remote.boot_id();
            if look.as_ref().is_ok_and(|now| now != before) {
                return Ok(());
            }
            if Instant::now() >= end || stop() {
                return Err(match look {
                    Ok(_) => Error::failure(
                        "the server answers, and has not started again: look at it in Vultr's console, then run the same command again",
                    ),
                    Err(e) => e,
                });
            }
            thread::sleep(self.join_pause);
        }
    }
}
