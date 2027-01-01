//! What is particular to taking an app away: the plan and run of what 1Password still holds of an
//! app the record no longer holds, and the order of a remove.

use drydock_core::error::{Error, Result};

use super::Job;
use super::key::not_drydocks;
use super::rows::{Built, key_removal, token_removal};
use super::run::Course;
use crate::engine::event::{Ending, Event};
use crate::engine::plan::{Plan, SSH_KEY, Step};
use crate::engine::{Action, Engine, Prepared};
use crate::remote::Remote;
use crate::tofu::Tofu;

impl Engine<'_> {
    // The purge of an app the record no longer holds, planned from what 1Password holds: neither
    // the record nor the server says what is left of it. `None` for any other action.
    pub(super) fn leftovers(&self, held: &Prepared, job: &Job) -> Result<Option<Plan>> {
        let (server, app) = (job.server, job.app);
        if !job.purge() || held.record.apps.contains_key(app) {
            return Ok(None);
        }
        let mut steps = Vec::new();
        let items = self.op_for_apps()?.login_key_items(server, app)?;
        if items.ssh_key.or(items.note).is_some() {
            steps.push(key_removal(app));
        } else if items.foreign {
            return Err(not_drydocks(job));
        }
        if held.kept_tokens.contains(app) {
            steps.push(token_removal(app));
        }
        if steps.is_empty() {
            return Err(Error::failure(format!(
                "{app} is not on {server}, and 1Password holds nothing of it"
            )));
        }
        Ok(Some(Plan {
            title: format!(
                "Finish removing app {app} from {server}: what 1Password still holds; whatever of the app is left on the server is not touched"
            ),
            steps,
        }))
    }

    // The run of the leftovers plan. Its caller still holds the work folder's lock, so no add of
    // the same app can record a key whose private half is then deleted.
    pub(super) fn finish_removal(
        &self,
        job: &Job,
        left: &Plan,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> Result<Ending> {
        let mut c = Course::new(emit, stop);
        self.delete_items(job, &left.steps, 0, &mut c);
        Ok(c.finish())
    }

    // The connector's stop (a row only when the last public app goes), then OpenTofu's one apply
    // that takes the addresses down with its state stored, each only when it has rows and the
    // step before it was done, and each followed by the ask. The connector never runs without its
    // tunnel, and no Service or tunnel is left that no entry names. Whether the run goes on.
    pub(super) fn take_down_addresses(
        &self,
        held: &mut Prepared,
        tofu: &Tofu,
        action: &Action,
        remote: &Remote,
        built: &Built,
        c: &mut Course,
    ) -> bool {
        self.stop_the_connector_first(remote, built, c)
            && (built.apply.is_empty()
                || (self.apply_address(held, tofu, action, built, c) && c.asked()))
    }

    // The connector's stop, when the plan has it. Whether the run goes on.
    pub(super) fn stop_the_connector_first(
        &self,
        remote: &Remote,
        built: &Built,
        c: &mut Course,
    ) -> bool {
        built.connector.is_none_or(|at| {
            c.step(at, || {
                remote.stop_tunnel_held(self.connector_window).map(drop)
            });
            c.asked()
        })
    }

    // The server, then (purging) the purge, the entry out of the record, and (purging) the key
    // item and the kept token. The entry stays while the server still has the app's home to purge, so a rerun finds
    // the app by it; the items go after the entry, since a key in the record whose private
    // half is gone would be trusted by a later add, and a stop heard between them leaves items
    // that a rerun deletes from what 1Password holds. The entry goes only when every step before
    // it was done. When it cannot be taken out, that is the record row's failure.
    pub(super) fn remove(
        &self,
        held: &mut Prepared,
        job: &Job,
        remote: &Remote,
        built: &Built,
        c: &mut Course,
    ) -> Result<()> {
        self.call_server(held, job, remote, built, c);
        if !c.go_on() || (job.purge() && !c.asked()) {
            return Ok(());
        }
        let mut at = built.server_rows.end;
        if job.purge() {
            let mut said = String::new();
            let went_on = c.step(at, || {
                let serial = held.storage.as_ref().map(|s| &s.serial);
                said = remote.purge(job.app, serial)?;
                Ok(())
            });
            if !said.is_empty() {
                c.emit(Event::Note { message: said });
            }
            if !went_on {
                return Ok(());
            }
            at += 1;
        }
        self.write_entry(held, job, None)?;
        if job.purge() {
            // The record's row is the last.
            let end = built.plan.steps.len() - 1;
            self.delete_items(job, &built.plan.steps[at..end], at, c);
        }
        Ok(())
    }

    // Deletes the items `rows` name, the first of them the plan's row `first`; a stop is asked
    // before each. An item 1Password does not hold is already gone, and one the owner made is not
    // touched.
    fn delete_items(&self, job: &Job, rows: &[Step], first: usize, c: &mut Course) {
        for (at, row) in rows.iter().enumerate() {
            if !c.asked() {
                return;
            }
            c.step(first + at, || {
                let op = self.op_for_apps()?;
                if row.target.starts_with(SSH_KEY) {
                    op.delete_login_key(job.server, job.app)
                } else {
                    op.delete_token(job.server, job.app)
                }
            });
        }
    }
}
