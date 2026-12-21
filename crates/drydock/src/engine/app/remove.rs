//! What is particular to taking an app away: the order of a remove.

use drydock_core::error::Result;

use super::rows::Built;
use super::run::Course;
use super::{Held, Job};
use crate::engine::Engine;
use crate::engine::event::Event;
use crate::remote::Remote;

impl Engine<'_> {
    // The server, then (purging) the purge, the entry out of the record, and (purging) the key
    // item. The entry stays while the server still has the app's home to purge, so a rerun finds
    // the app by it; the key item goes after the entry, since a key in the record whose private
    // half is gone would be trusted by a later add, and a stop heard between them leaves an item
    // that a rerun deletes from what 1Password holds. The entry goes only when every step before
    // it was done. When it cannot be taken out, that is the record row's failure.
    pub(super) fn remove(
        &self,
        held: &mut Held,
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
                said = remote.purge(job.app)?;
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
