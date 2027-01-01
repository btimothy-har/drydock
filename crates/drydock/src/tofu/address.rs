//! What an app's addresses ask of OpenTofu and what its plan says back: the apps a server wants,
//! rendered for the description's `apps` variable with the zone of each public host; the plan's
//! objects told from the machine, the drift lines and the names in an "already exists" failure;
//! and the steps that define a Service or the tunnel (`define_service`, `define_public`).

use std::collections::{BTreeMap, BTreeSet};

use drydock_core::error::{Error, Result};
use drydock_core::process::Secret;
use drydock_core::types::{AppName, Hostname, Port, ServerName, ServiceName, Zone};
use serde::Serialize;

use super::{Inputs, Summary};
use crate::cloudflare::Credential;
use crate::engine::plan::{Account, Step, Verb};
use crate::model::{App, Settings};

// Environment variables reach `tofu` as variables of the description or as the provider's
// credential, which `ps` cannot show.
const APPS: &str = "TF_VAR_apps";
pub(super) const CLOUDFLARE_TOKEN: &str = "CLOUDFLARE_API_TOKEN";
const SERVICE: &str = "tailscale_service";
const TUNNEL: &str = "cloudflare_zero_trust_tunnel_cloudflared";
const ROUTE: &str = "cloudflare_zero_trust_tunnel_cloudflared_config";
const RECORD: &str = "cloudflare_dns_record";

#[derive(Serialize)]
struct Wanted<'a> {
    port: Port,
    private: Option<&'a ServiceName>,
    public: Option<&'a Hostname>,
    zone: Option<&'a Zone>,
}

/// What the description's address layers are fed: the server's apps as JSON (a secret only in
/// how it travels) with the zone of each public host, the settings' tag for the Services and,
/// when a Cloudflare credential is given, its account for the tunnel and its token.
pub struct Addresses {
    apps: Secret,
    app_tag: String,
    cloudflare: Option<(String, Secret)>,
}

// The longest domain the host is, or is under.
pub fn zone_of<'a>(host: &Hostname, domains: &'a [Zone]) -> Option<&'a Zone> {
    domains
        .iter()
        .filter(|d| host.as_str() == d.as_str() || host.as_str().ends_with(&format!(".{d}")))
        .max_by_key(|d| d.as_str().len())
}

impl Addresses {
    /// A public host with no credential, or under none of its domains, is refused here, before
    /// any `tofu` runs.
    pub fn new(
        settings: &Settings,
        apps: &BTreeMap<AppName, App>,
        cloudflare: Option<Credential>,
    ) -> Result<Addresses> {
        // Each address is an entry of its own, a service's under its whole name.
        let mut wanted: BTreeMap<String, Wanted> = BTreeMap::new();
        for (name, address) in (apps.iter())
            .flat_map(|(name, app)| app.addresses().map(move |address| (name, address)))
        {
            let zone = match (address.public, &cloudflare) {
                (None, _) => None,
                (Some(host), None) => {
                    return Err(Error::failure(format!(
                        "{host} needs Cloudflare, which is not set up: set it up on the drydock screen (Enter on the Cloudflare row)"
                    )));
                }
                (Some(host), Some(credential)) => {
                    let zone = zone_of(host, &credential.domains).ok_or_else(|| {
                        Error::failure(format!(
                            "{host} is under none of the domains the token sees in Cloudflare: give the token Zone Read for that domain in Cloudflare"
                        ))
                    })?;
                    Some(zone)
                }
            };
            let app = Wanted {
                port: address.port,
                private: address.private,
                public: address.public,
                zone,
            };
            wanted.insert(address.name(name), app);
        }
        let json = serde_json::to_string(&wanted).expect("these types serialise");
        Ok(Addresses {
            apps: Secret::text(json)?,
            app_tag: settings.tags.app.to_string(),
            cloudflare: cloudflare.map(|c| (c.account.to_string(), c.token)),
        })
    }

    pub fn add_to(self, inputs: &mut Inputs) {
        inputs.vars.push(("tailscale_app_tag", self.app_tag));
        if let Some((account, token)) = self.cloudflare {
            inputs.vars.push(("cloudflare_account_id", account));
            inputs.rendered.push((CLOUDFLARE_TOKEN, token));
        }
        inputs.rendered.push((APPS, self.apps));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Create,
    Update,
    Delete,
    Replace,
}

impl Action {
    pub(super) fn parse(word: &str) -> Option<Action> {
        match word {
            "create" => Some(Action::Create),
            "update" => Some(Action::Update),
            "delete" => Some(Action::Delete),
            "replace" => Some(Action::Replace),
            _ => None,
        }
    }
}

/// One object a plan changes, or found changed outside drydock, by its address in the
/// description: `kind.name["key"]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    pub addr: String,
    pub action: Action,
}

impl Resource {
    pub fn kind(&self) -> &str {
        kind(&self.addr)
    }

    /// What a person knows the object by: a Service's private name, a record's host.
    pub fn key(&self) -> Option<&str> {
        key(&self.addr)
    }
}

fn kind(addr: &str) -> &str {
    addr.split('.').next().unwrap_or("")
}

fn key(addr: &str) -> Option<&str> {
    let (_, rest) = addr.split_once("[\"")?;
    rest.strip_suffix("\"]")
}

/// Where the description has the DNS record of a public host.
pub fn record_addr(host: &Hostname) -> String {
    format!("{RECORD}.public[\"{host}\"]")
}

/// What a person does about an address that is not as the record has it. The change comes first:
/// after a cut one the record still names what it turned off, and an add would make that again.
pub const MENDS_AN_ADDRESS: &str = "if a change of its app's addresses was cut off, run that change again, else the app's add or remove";

/// An address object in a person's words.
pub fn describe(addr: &str) -> String {
    if addr.is_empty() {
        return "an object".to_owned();
    }
    match (kind(addr), key(addr)) {
        (SERVICE, Some(name)) => format!("svc:{name}"),
        (RECORD, Some(host)) => host.to_owned(),
        (TUNNEL, Some(name)) => format!("tunnel {name}"),
        _ => addr.to_owned(),
    }
}

fn is_address(resource: &Resource) -> bool {
    [SERVICE, TUNNEL, ROUTE, RECORD].contains(&resource.kind())
}

/// The first object a plan changes that is not an app's address (a Service, a tunnel, its route
/// or a DNS record): the machine, for one.
pub fn not_an_address(plan: &Summary) -> Option<&Resource> {
    plan.resources.iter().find(|r| !is_address(r))
}

/// The first app address object (a Service, a tunnel, its route or a DNS record) the plan changes.
pub fn first_address(plan: &Summary) -> Option<&Resource> {
    plan.resources.iter().find(|r| is_address(r))
}

/// The first object the plan changes that is neither an app's address nor one of `own`.
pub fn outside<'p>(plan: &'p Summary, own: &[&str]) -> Option<&'p Resource> {
    plan.resources
        .iter()
        .find(|r| !is_address(r) && !own.contains(&r.addr.as_str()))
}

/// The first object the plan makes, by creating it or replacing it.
pub fn first_made(plan: &Summary) -> Option<&Resource> {
    plan.resources
        .iter()
        .find(|r| matches!(r.action, Action::Create | Action::Replace))
}

/// Whether the plan destroys a tunnel, whose connector must be stopped first: Cloudflare refuses
/// to delete a tunnel that is connected.
pub fn destroys_tunnel(plan: &Summary) -> bool {
    plan.resources
        .iter()
        .any(|r| r.kind() == TUNNEL && matches!(r.action, Action::Delete | Action::Replace))
}

// The keys of the objects of `kind` the plan creates, which no state of this server holds yet.
fn created<'a>(plan: &'a Summary, kind: &str) -> Vec<&'a str> {
    plan.resources
        .iter()
        .filter(|r| r.kind() == kind && r.action == Action::Create)
        .filter_map(Resource::key)
        .collect()
}

/// Whether the plan makes this object for the tunnel itself: the tunnel, or its route.
pub fn makes_the_tunnel(resource: &Resource) -> bool {
    [TUNNEL, ROUTE].contains(&resource.kind()) && resource.action == Action::Create
}

/// The private names of the Services the plan creates.
pub fn created_services(plan: &Summary) -> Vec<&str> {
    created(plan, SERVICE)
}

/// The hosts of the DNS records the plan creates.
pub fn created_hosts(plan: &Summary) -> Vec<&str> {
    created(plan, RECORD)
}

/// The plan with the address objects left out and its counts made again from what is left, so
/// that the machine's row counts the machine alone.
pub fn machine_only(plan: &Summary) -> Summary {
    let own = plan
        .resources
        .iter()
        .filter(|r| !is_address(r))
        .cloned()
        .collect();
    Summary {
        machine_made: plan.machine_made,
        drift: plan.drift.clone(),
        ..Summary::of(own)
    }
}

/// One line for each object the plan found changed outside drydock.
pub fn drift(plan: &Summary) -> Vec<String> {
    plan.drift
        .iter()
        .map(|r| {
            let deleted = r.action == Action::Delete;
            let said = |name: &str, place: &str| {
                let what = if deleted { "deleted" } else { "edited" };
                format!("{name} was {what} in {place}")
            };
            match (r.kind(), r.key()) {
                (SERVICE, Some(name)) => {
                    said(&format!("Tailscale Service {name}"), "the admin console")
                }
                (RECORD, Some(host)) if !deleted => format!(
                    "Cloudflare record {host} was edited in the dashboard (its content now differs from what OpenTofu made)"
                ),
                (RECORD, Some(host)) => said(&format!("Cloudflare record {host}"), "the dashboard"),
                (TUNNEL, Some(name)) => said(&format!("Cloudflare tunnel {name}"), "the dashboard"),
                (ROUTE, Some(name)) => {
                    said(&format!("Cloudflare route list of {name}"), "the dashboard")
                }
                _ if deleted => format!("{} was deleted outside drydock", r.addr),
                _ => format!("{} was changed outside drydock", r.addr),
            }
        })
        .collect()
}

/// The steps that define, change or remove the Services a plan names. A Service's host is
/// approved by the tailnet's policy when it has an auto-approval for the apps' tag, which drydock
/// does not read, and else by the owner in Tailscale's console: a new Service is followed by that
/// step, and so is every private app's Service when the plan makes the machine, because a new
/// device is a new host to approve. The steps carry no undo: the action owns it.
pub fn define_service(plan: &Summary, apps: &BTreeMap<AppName, App>) -> Vec<Step> {
    let mut services: Vec<(&str, &Resource)> = plan
        .resources
        .iter()
        .filter(|r| r.kind() == SERVICE)
        .filter_map(|r| Some((r.key()?, r)))
        .collect();
    services.sort_by_key(|(name, _)| *name);
    let mut approve: BTreeSet<&str> = services
        .iter()
        .filter(|(_, r)| matches!(r.action, Action::Create | Action::Replace))
        .map(|(name, _)| *name)
        .collect();
    // An app the record still holds has no Service the plan deletes, so every private name
    // here is one to approve.
    if plan.machine_made {
        approve.extend(
            apps.values()
                .flat_map(App::addresses)
                .filter_map(|address| address.private)
                .map(ServiceName::as_str),
        );
    }
    let mut steps = Vec::new();
    if !services.is_empty() {
        let own = Summary::of(services.iter().map(|(_, r)| (*r).clone()).collect());
        let names: Vec<&str> = services.iter().map(|(n, _)| *n).collect();
        steps.push(step(
            Account::Tailscale,
            own.verb(),
            format!("private address: {} ({})", names.join(", "), own.counts()),
        ));
    }
    steps.extend(approve.into_iter().map(|name| {
        step(
            Account::Tailscale,
            Verb::ByHand,
            format!("approve {name} in Tailscale if required"),
        )
    }));
    steps
}

/// The step that defines, changes or removes the tunnel, its route and the DNS records a plan
/// names; none when the plan holds no Cloudflare object. The step carries no undo.
pub fn define_public(server: &ServerName, plan: &Summary) -> Option<Step> {
    let of = |kind: &str| -> Vec<&Resource> {
        plan.resources.iter().filter(|r| r.kind() == kind).collect()
    };
    let (tunnel, route, records) = (of(TUNNEL), of(ROUTE), of(RECORD));
    let all: Vec<Resource> = [&tunnel, &route, &records]
        .into_iter()
        .flatten()
        .map(|r| (*r).clone())
        .collect();
    if all.is_empty() {
        return None;
    }
    let mut hosts: Vec<&str> = records.iter().filter_map(|r| r.key()).collect();
    hosts.sort_unstable();
    let object = if hosts.is_empty() {
        format!("tunnel: {server}")
    } else {
        format!("address: {}", hosts.join(", "))
    };
    let own = Summary::of(all);
    Some(step(
        Account::Cloudflare,
        own.verb(),
        format!("{object} ({})", own.counts()),
    ))
}

fn step(account: Account, verb: Verb, target: String) -> Step {
    Step {
        account,
        verb,
        target,
        undo: None,
        server: None,
        footnote: None,
    }
}
