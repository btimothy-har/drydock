//! What an add or a remove checks before it changes anything: that no other server holds the names
//! an add wants, that OpenTofu's plan over the apps as the action leaves them reaches nothing but
//! addresses, that a remove's plan makes none, and that the objects an add's plan creates are not
//! already held in the vendors' accounts by someone else.

use std::collections::BTreeMap;

use drydock_core::error::{Error, Result};
use drydock_core::types::{AppName, Zone};

use super::Job;
use crate::engine::destroy::any_public;
use crate::engine::{Engine, Prepared};
use crate::model::App;
use crate::tailscale::Client;
use crate::tofu::address::{
    created_hosts, created_services, describe, first_made, not_an_address, zone_of,
};
use crate::tofu::{Mode, Summary, Tofu};
use crate::vendor::Vendors;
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
                    "the private name {name} is already used by app {app} on {server}: choose another app name"
                )));
            }
            if let Some(host) = wanted
                .public
                .as_ref()
                .filter(|h| held.public.as_ref() == Some(h))
            {
                return Err(Error::failure(format!(
                    "the host {host} is already used by app {app} on {server}: choose another app name or another domain"
                )));
            }
        }
    }
    Ok(())
}

impl<'a> Engine<'a> {
    // Refuses the action with the words a person can act on, before the entry, the key or the
    // server is touched. OpenTofu only plans, and keeps the plan to apply when `save`; the
    // vendors are only read. `apps` are the apps OpenTofu is given, as the action leaves them;
    // Cloudflare is asked for the token's domains when one is public before the action or after it.
    pub(super) fn check_addresses(
        &self,
        lock: &Lock,
        p: &Prepared,
        job: &Job,
        apps: &BTreeMap<AppName, App>,
        save: bool,
    ) -> Result<(Tofu<'a>, Summary)> {
        if let Some(wanted) = job.wanted() {
            refuse_a_name_of_another_server(p, wanted)?;
        }
        let before = &p.record.apps;
        let credential = self.credential_of(if any_public(before) { before } else { apps })?;
        let domains: Vec<Zone> = credential.iter().flat_map(|c| c.domains.clone()).collect();
        let inputs = self.machine_inputs(p, job.server)?;
        let tofu = self.tofu_over(lock, p, inputs, apps, credential)?;
        if let Some(wanted) = job.wanted()
            && let Some(host) = &wanted.public
            && !domains
                .iter()
                .any(|domain| host.as_str() == format!("{}.{domain}", job.app))
        {
            let names: Vec<&str> = domains.iter().map(Zone::as_str).collect();
            return Err(Error::failure(format!(
                "{host} is not {} under a domain the token sees in Cloudflare: those domains are {}: add the app under one of them",
                job.app,
                names.join(", ")
            )));
        }
        tofu.init()?;
        let changes = if save {
            tofu.plan_to_apply(Mode::Apply)?
        } else {
            tofu.plan(Mode::Apply)?
        };
        if let Some(other) = not_an_address(&changes) {
            return Err(Error::failure(format!(
                "OpenTofu's plan for {server} also changes {}, which an app does not touch: nothing was done; drydock server update {server} shows that change and, when it is in place, makes it",
                other.addr,
                server = job.server
            )));
        }
        // The plan covers every app that stays: an address of one of them that went missing, or
        // one whose own remove was cut short, would be made again, with an approval a remove
        // never asks for.
        if job.wanted().is_none()
            && let Some(made) = first_made(&changes)
        {
            return Err(Error::failure(format!(
                "OpenTofu's plan for {} also creates {}, which removing an app does not do: nothing was done; run the add or the remove of the app it belongs to again, then remove this one",
                job.server,
                describe(&made.addr)
            )));
        }
        let services = created_services(&changes);
        if !services.is_empty() {
            let client = Client::new(
                self.runner,
                self.item.field("tailscale client id")?,
                self.item.field("tailscale client secret")?,
            );
            for name in services {
                if client.has_service(name)? {
                    return Err(Error::failure(format!(
                        "a Service named {name} already exists in Tailscale and is not one this server made: choose another app name, or delete that Service in Tailscale's console if nothing uses it"
                    )));
                }
            }
        }
        let hosts = created_hosts(&changes);
        if let Some(token) = tofu.cloudflare_token() {
            let public = apps.values().filter_map(|app| app.public.as_ref());
            for (host, zone) in public.filter_map(|host| Some((host, zone_of(host, &domains)?))) {
                if hosts.contains(&host.as_str())
                    && Vendors::new(self.runner).cloudflare_has_record(
                        token,
                        zone,
                        host.as_str(),
                    )?
                {
                    return Err(Error::failure(format!(
                        "a DNS record for {host} already exists in Cloudflare and is not one this server made: choose another app name or another domain, or delete that record in the Cloudflare dashboard if nothing uses it"
                    )));
                }
            }
        }
        Ok((tofu, changes))
    }
}
