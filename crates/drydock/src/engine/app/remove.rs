//! What is particular to taking an app away: the plan and run of what 1Password still holds of an
//! app the record no longer holds, and the order of a remove.

use drydock_core::error::{Error, Result};

use super::Job;
use super::key::refuse_foreign;
use super::rows::{Built, key_removal};
use super::run::Course;
use crate::engine::event::{Ending, Event};
use crate::engine::plan::Plan;
use crate::engine::{Action, Engine, Prepared};
use crate::op::server::login_key_title;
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
        let title = login_key_title(server, app);
        let Some(item) = self.op_for_apps()?.item(title.as_str())? else {
            return Err(Error::failure(format!(
                "{app} is not on {server}, and 1Password holds nothing of it"
            )));
        };
        refuse_foreign(&item, &title)?;
        Ok(Some(Plan {
            title: format!(
                "Finish removing app {app} from {server}: what 1Password still holds; whatever of the app is left on the server is not touched"
            ),
            steps: vec![key_removal(app)],
        }))
    }

    // The run of the leftovers plan. Its caller still holds the work folder's lock, so no add of
    // the same app can record a key whose private half is then deleted.
    pub(super) fn finish_removal(
        &self,
        job: &Job,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> Result<Ending> {
        let mut c = Course::new(emit, stop);
        if c.asked() {
            c.step(0, || self.delete_key(job));
        }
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
        if let Some(at) = built.connector {
            c.step(at, || {
                remote.stop_tunnel_held(self.connector_window).map(drop)
            });
            if !c.asked() {
                return false;
            }
        }
        built.apply.is_empty() || (self.apply_address(held, tofu, action, built, c) && c.asked())
    }

    // The server, then (purging) the purge, the entry out of the record, and (purging) the key
    // item. The entry stays while the server still has the app's home to purge, so a rerun finds
    // the app by it; the key item goes after the entry, since a key in the record whose private
    // half is gone would be trusted by a later add, and a stop heard between them leaves an item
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
        if job.purge() && c.asked() {
            c.step(at, || self.delete_key(job));
        }
        Ok(())
    }

    // An item 1Password does not hold is already gone, and one the owner made is not touched.
    fn delete_key(&self, job: &Job) -> Result<()> {
        self.op_for_apps()?.delete_login_key(job.server, job.app)
    }
}
