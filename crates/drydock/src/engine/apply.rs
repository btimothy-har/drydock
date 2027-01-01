//! The apply of a server's plan and the writes that store what it did.

use drydock_core::error::{Error, Result};
use drydock_core::types::ServerName;

use super::destroy::any_public;
use super::event::Event;
use super::{Action, Engine, Prepared};
use crate::store::{StateFile, Write};
use crate::tofu::Tofu;

impl Engine<'_> {
    // Stores the folder's state with the record, and removes the folder once the store holds it.
    // When the store refuses the write, the folder stays, and the error says so.
    pub(super) fn store_folder(&self, p: &mut Prepared, name: &ServerName) -> Result<()> {
        let dir = p
            .dir
            .take()
            .expect("the folder is held until its first write");
        let folder = dir.folder().to_owned();
        let write = Write {
            server: name.clone(),
            record: p.record.clone(),
            state: dir.state()?,
        };
        dir.write_through(self.store, write).map_err(|e| {
            Error::failure(format!(
                "{}; the state stays in {}: run the same command again",
                e.message,
                folder.display()
            ))
        })
    }

    // A plan that makes a machine voids the key and the device the record holds, for they belong
    // to a machine the state no longer holds: the record in the folder is cleared of them before
    // the apply, so a crash after the apply leaves no old key to refuse the new machine with, nor
    // the id of a machine already removed. A plan that leaves the machine as it is keeps them.
    pub(super) fn apply(
        &self,
        p: &mut Prepared,
        tofu: &Tofu,
        action: &Action,
        renewed: bool,
        step: usize,
        emit: &mut dyn FnMut(Event),
    ) -> Result<()> {
        if renewed {
            p.record.host_key = None;
            p.record.device_id = None;
        }
        p.dir().put_record(&p.record)?;
        let mut said = Vec::new();
        let applied = tofu.apply(&mut said);
        // `tofu` has ended, so its lines come now, together, not while it ran.
        for event in Event::output(step, said) {
            emit(event);
        }
        // A failed read is no token: the run then says there is none.
        if applied.is_ok()
            && matches!(action, Action::AddApp { .. } | Action::SwitchApp { .. })
            && any_public(&p.record.apps)
        {
            p.run_token = tofu.run_token().ok().flatten();
        }
        // The state OpenTofu wrote is stored, whether or not it succeeded; but a destroy that
        // succeeded has nothing worth storing, for its end forgets the server.
        let destroyed = matches!(action, Action::Destroy { .. }) && applied.is_ok();
        let stored = if destroyed {
            Ok(())
        } else {
            self.store_applied(p, action.name())
        };
        match (applied, stored) {
            (Ok(_), stored) => stored,
            (Err(e), Ok(())) => Err(e),
            (Err(e), Err(more)) => Err(Error::failure(format!("{}; {}", e.message, more.message))),
        }
    }

    // Stores the folder's state when the store does not hold those bytes: a new server's, or one
    // the apply moved on or rewrote. A failed apply that wrote no state stores nothing.
    fn store_applied(&self, p: &mut Prepared, name: &ServerName) -> Result<()> {
        let held = p
            .row
            .as_ref()
            .and_then(|row| row.state.as_ref())
            .map(StateFile::bytes);
        let newer = p
            .dir()
            .state()?
            .is_some_and(|state| held != Some(state.bytes()));
        if newer {
            self.store_folder(p, name)
        } else {
            Ok(())
        }
    }

    // The machine answers a login; the host key it was trusted by and the device the wait found
    // are recorded once it has, for only then is the machine known to be this server's.
    pub(super) fn log_in_and_record(&self, p: &mut Prepared, name: &ServerName) -> Result<()> {
        let host = format!("{name}.{}", p.settings.tailnet);
        let pinned = p.record.host_key.clone();
        let seen = self.wait_for_login(name, &host, pinned.as_ref())?;
        let stored = p.row.as_ref().and_then(|row| row.record.device_id.as_ref());
        let device_changed = p.record.device_id.as_ref() != stored;
        if pinned.as_ref() != Some(&seen) || device_changed {
            p.record.host_key = Some(seen);
            self.store.write(Write {
                server: name.clone(),
                record: p.record.clone(),
                state: None,
            })?;
        }
        Ok(())
    }
}
