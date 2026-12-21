//! What an add checks before it changes anything: that no other server holds the names it wants.

use drydock_core::error::{Error, Result};

use crate::engine::Prepared;
use crate::model::App;

// A name another server's app holds is one the tailnet or the zone would hold twice.
pub(super) fn refuse_a_name_of_another_server(p: &Prepared, wanted: &App) -> Result<()> {
    for (server, record) in &p.others {
        for (app, held) in &record.apps {
            if let Some(name) = wanted
                .private
                .as_ref()
                .filter(|n| held.private.as_ref() == Some(n))
            {
                return Err(Error::failure(format!(
                    "the private name {name} is already used by app {app} on {server}: choose another private name"
                )));
            }
            if let Some(host) = wanted
                .public
                .as_ref()
                .filter(|h| held.public.as_ref() == Some(h))
            {
                return Err(Error::failure(format!(
                    "the host {host} is already used by app {app} on {server}: choose another host"
                )));
            }
        }
    }
    Ok(())
}
