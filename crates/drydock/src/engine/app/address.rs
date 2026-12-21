//! What an add checks before it changes anything: that no other server holds the names it wants
//! and that OpenTofu's plan over the apps reaches nothing but addresses.

use std::collections::BTreeMap;

use drydock_core::error::{Error, Result};
use drydock_core::types::AppName;

use super::Job;
use crate::engine::{Engine, Prepared};
use crate::model::App;
use crate::tofu::Mode;
use crate::tofu::address::not_an_address;
use crate::workdir::Lock;

// A name another server's app holds is one the tailnet or the zone would hold twice.
fn refuse_a_name_of_another_server(p: &Prepared, wanted: &App) -> Result<()> {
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

impl Engine<'_> {
    // Refuses the add with the words a person can act on, before the entry, the key or the
    // server is touched. OpenTofu only plans.
    pub(super) fn check_addresses(
        &self,
        lock: &Lock,
        p: &Prepared,
        job: &Job,
        wanted: &App,
        apps: &BTreeMap<AppName, App>,
    ) -> Result<()> {
        refuse_a_name_of_another_server(p, wanted)?;
        let credential = self.credential_of(apps)?;
        let inputs = self.machine_inputs(p, job.server)?;
        let tofu = self.tofu_over(lock, p, inputs, apps, credential)?;
        tofu.init()?;
        let changes = tofu.plan(Mode::Apply)?;
        if let Some(other) = not_an_address(&changes) {
            return Err(Error::failure(format!(
                "OpenTofu's plan for {server} also changes {}, which an app does not touch: nothing was done; the plan of drydock server new {server} shows that change before it does anything",
                other.addr,
                server = job.server
            )));
        }
        Ok(())
    }
}
