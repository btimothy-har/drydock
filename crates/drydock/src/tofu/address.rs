//! What an app's addresses ask of OpenTofu: the apps a server wants, rendered for the
//! description's `apps` variable with the zone of each public host.

use std::collections::BTreeMap;

use drydock_core::error::{Error, Result};
use drydock_core::process::Secret;
use drydock_core::types::{AppName, Hostname, Port, ServiceName, Zone};
use serde::Serialize;

use super::{Inputs, Summary};
use crate::cloudflare::{Credential, ITEM};
use crate::model::{App, Settings};

// Environment variables reach `tofu` as variables of the description or as the provider's
// credential, which `ps` cannot show.
const APPS: &str = "TF_VAR_apps";
pub(super) const CLOUDFLARE_TOKEN: &str = "CLOUDFLARE_API_TOKEN";
const SERVICE: &str = "tailscale_service";
const TUNNEL: &str = "cloudflare_zero_trust_tunnel_cloudflared";
const ROUTE: &str = "cloudflare_zero_trust_tunnel_cloudflared_config";
const RECORD: &str = "cloudflare_dns_record";

// Said after what is wrong with a public host: both ways out end in the same item.
fn edit_cloudflare() -> String {
    format!("edit the item \"{ITEM}\" in 1Password, or set Cloudflare up on the drydock screen")
}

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
        let mut wanted: BTreeMap<&AppName, Wanted> = BTreeMap::new();
        for (name, app) in apps {
            let zone = match (&app.public, &cloudflare) {
                (None, _) => None,
                (Some(host), None) => {
                    return Err(Error::failure(format!(
                        "{host} needs Cloudflare, which is not set up: {}",
                        edit_cloudflare()
                    )));
                }
                (Some(host), Some(credential)) => {
                    let zone = zone_of(host, &credential.domains).ok_or_else(|| {
                        Error::failure(format!(
                            "{host} is under none of the domains of the Cloudflare item: {}",
                            edit_cloudflare()
                        ))
                    })?;
                    Some(zone)
                }
            };
            let app = Wanted {
                port: app.port,
                private: app.private.as_ref(),
                public: app.public.as_ref(),
                zone,
            };
            wanted.insert(name, app);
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

/// An object in the words of an "already exists" failure.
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
