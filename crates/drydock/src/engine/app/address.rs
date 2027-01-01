//! What an add, a switch or a remove checks before it changes anything: that no other server holds
//! the names it wants, that OpenTofu's plan over the apps as the action leaves them reaches nothing
//! but addresses, that a remove's plan makes none, and that the objects a plan creates are not
//! already held in the vendors' accounts by someone else. An add's or a switch's plan leaves out
//! the hosts of other apps that are down.

use std::collections::BTreeMap;

use drydock_core::error::{Error, Result};
use drydock_core::types::{AppName, Zone};

use super::Job;
use crate::engine::destroy::any_public;
use crate::engine::{Engine, Prepared};
use crate::model::{App, owner_words, shared_name};
use crate::tailscale::Client;
use crate::tofu::address::{
    MENDS_AN_ADDRESS, created_hosts, created_services, describe, first_made, makes_the_tunnel,
    not_an_address, record_addr, zone_of,
};
use crate::tofu::{Mode, Summary, Tofu};
use crate::vendor::Vendors;
use crate::workdir::Lock;

// A name another server's app holds is one the tailnet or the zone would hold twice.
fn refuse_a_name_of_another_server(p: &Prepared, app: &AppName, wanted: &App) -> Result<()> {
    for (server, record) in &p.others {
        if let Some((name, _, other)) = shared_name((app, wanted), &record.apps) {
            return Err(Error::failure(format!(
                "the name {name} is already used by {other} on {server}: choose another name"
            )));
        }
        let pairs = (record.apps.iter()).flat_map(|(app, held)| {
            let pair = move |ours| held.addresses().map(move |theirs| (app, ours, theirs));
            wanted.addresses().flat_map(pair)
        });
        for (app, ours, theirs) in pairs {
            if let Some(name) = ours.private.filter(|_| ours.private == theirs.private) {
                return Err(Error::failure(format!(
                    "the private name {name} is already used by app {app} on {server}: choose another app name"
                )));
            }
            if let Some(host) = ours.public.filter(|_| ours.public == theirs.public) {
                return Err(Error::failure(format!(
                    "the host {host} is already used by app {app} on {server}: choose another app name or another domain"
                )));
            }
        }
    }
    Ok(())
}

// The record still names the host of another app, or of a service this action does not name, whose
// switch to private or remove was cut short, or whose add was, and a plan over all apps would make
// it. Whether that host goes on the Internet is for the action on its own address, so the plan is
// made again without it: of what it is to change, all but the records of those hosts, and but a
// new tunnel when it would serve no other. A tunnel that is there may go on routing them, which
// reaches nobody without the record (see the ASSUMPTION in `switch.rs`). The plan, and the hosts
// it leaves down.
fn leave_others_down(
    tofu: &Tofu,
    changes: Summary,
    job: &Job,
    apps: &BTreeMap<AppName, App>,
    save: bool,
) -> Result<(Summary, Vec<String>)> {
    let made = created_hosts(&changes);
    let (said, records): (Vec<String>, Vec<String>) = (apps.iter())
        .flat_map(|(app, held)| held.addresses().map(move |it| (app, it)))
        .filter(|(app, it)| *app != job.app || !job.names(it.service))
        .filter_map(|(app, it)| Some((app, it.service, it.public?)))
        .filter(|(_, _, host)| made.contains(&host.as_str()))
        .map(|(app, service, host)| {
            let to_have_it = match service {
                None => format!("run the add of {app} again"),
                Some(service) => format!("set the address of service {service} again"),
            };
            let said = format!("{host} of {} is down and stays so: if a change of {app}'s addresses or its remove was cut off, run that again; to have the host, {to_have_it}.", owner_words(app, service));
            (said, record_addr(host))
        })
        .unzip();
    if said.is_empty() {
        return Ok((changes, said));
    }
    let all_down = apps.values().flat_map(App::hosts).count() == said.len();
    let rest: Vec<&str> = (changes.resources.iter())
        .filter(|resource| !(all_down && makes_the_tunnel(resource)))
        .map(|resource| resource.addr.as_str())
        .filter(|addr| !records.iter().any(|record| record == addr))
        .collect();
    Ok((tofu.plan_part(&rest, save)?, said))
}

impl<'a> Engine<'a> {
    // Refuses the action with the words a person can act on, before the entry, the key or the
    // server is touched. OpenTofu only plans, and keeps the plan to apply when `save`; the
    // vendors are only read. `apps` are the apps OpenTofu is given, as the action leaves them;
    // Cloudflare is asked for the token's domains when one is public before the action or after it.
    // Told too is each host of another app that the plan leaves down.
    pub(super) fn check_addresses(
        &self,
        lock: &Lock,
        p: &Prepared,
        job: &Job,
        apps: &BTreeMap<AppName, App>,
        save: bool,
    ) -> Result<(Tofu<'a>, Summary, Vec<String>)> {
        if let Some(wanted) = job.wanted() {
            refuse_a_name_of_another_server(p, job.app, wanted)?;
        }
        let before = &p.record.apps;
        let credential = self.credential_of(if any_public(before) { before } else { apps })?;
        let domains: Vec<Zone> = credential.iter().flat_map(|c| c.domains.clone()).collect();
        let inputs = self.machine_inputs(p, job.server)?;
        let tofu = self.tofu_over(lock, p, inputs, apps, credential)?;
        let named = (job.wanted().into_iter().flat_map(App::addresses))
            .filter(|it| job.names(it.service))
            .filter_map(|it| Some((it.name(job.app), it.public?)))
            .find(|(name, host)| {
                !(domains.iter()).any(|domain| host.as_str() == format!("{name}.{domain}"))
            });
        if let Some((name, host)) = named {
            let names: Vec<&str> = domains.iter().map(Zone::as_str).collect();
            return Err(Error::failure(format!(
                "{host} is not {name} under a domain the token sees in Cloudflare: those domains are {}: add the app under one of them",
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
                "OpenTofu's plan for {} also creates {}, which removing an app does not do: nothing was done; {MENDS_AN_ADDRESS}; then remove this one",
                job.server,
                describe(&made.addr)
            )));
        }
        let (changes, left_down) = match job.wanted() {
            Some(_) => leave_others_down(&tofu, changes, job, apps, save)?,
            None => (changes, Vec::new()),
        };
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
                        "a Tailscale Service named {name} already exists in Tailscale and is not one this server made: choose another app name, or delete that Service in Tailscale's console if nothing uses it"
                    )));
                }
            }
        }
        let hosts = created_hosts(&changes);
        if let Some(token) = tofu.cloudflare_token() {
            let public = apps.values().flat_map(App::hosts);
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
        Ok((tofu, changes, left_down))
    }
}
