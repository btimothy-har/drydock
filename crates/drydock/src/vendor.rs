//! The vendor seam: each call to Vultr and Tailscale that drydock makes through `curl`, run through
//! the process runner with its credential on standard input: the first start's read-only checks,
//! Vultr's regions and sizes for the new-server form's pick list and the plan's refusal of an id
//! Vultr does not sell, where a volume is and the one call that takes it off a machine
//! (`vultr_detach` says why OpenTofu does not), and the token and device list that `tailscale` uses
//! to remove a machine. Nothing here shows a credential: a failed call says what to check.

use std::collections::BTreeSet;

use drydock_core::error::{Error, Result};
use drydock_core::process::{Cmd, Program, Runner, Secret};
use drydock_core::types::{Hostname, VendorWord};
use serde_json::Value;

use crate::cloudflare::{Found, look};
use crate::operator::FirstStart;

/// The system every server is made with; Vultr must list it.
pub const VULTR_OS: &str = "Ubuntu 26.04 LTS x64";

const FLAGS: [&str; 5] = ["--silent", "--show-error", "--fail", "--max-time", "20"];
const VPCS: &str = "https://api.vultr.com/v2/vpcs?per_page=500";
const OS: &str = "https://api.vultr.com/v2/os?per_page=500";
const INSTANCES: &str = "https://api.vultr.com/v2/instances";
const BLOCKS: &str = "https://api.vultr.com/v2/blocks";
const REGIONS: &str = "https://api.vultr.com/v2/regions?per_page=500";
// Every family: the pick list groups the ones in `KINDS`, and what a person may type is not
// limited to what it offers. `locations` of each plan says where it is sold. One page: drydock does
// not follow Vultr's `meta.links.next`.
const PLANS: &str = "https://api.vultr.com/v2/plans?per_page=500";

// The kinds of server the pick list offers, by Vultr's plan `type`, in the order they are shown.
// Any other type (GPU, bare metal …) is left out of the list.
const KINDS: [(&str, &str); 4] = [
    ("vc2", "Regular"),
    ("vhf", "High frequency"),
    ("vhp", "High performance"),
    ("voc", "Dedicated CPU"),
];
const TOKEN: &str = "https://api.tailscale.com/api/v2/oauth/token";
const DEVICES: &str = "https://api.tailscale.com/api/v2/tailnet/-/devices";

const VULTR_REFUSED: &str = "Vultr refused the call or did not answer: check the API key and that this Mac's address is allowed in Vultr";
const TOKEN_REFUSED: &str = "Tailscale refused the client id and secret or did not answer: check them in the Tailscale console and that this Mac is online";
const DEVICES_REFUSED: &str = "Tailscale refused the device list or did not answer: add the scope \"devices:core\" to the client in the Tailscale console, and check that this Mac is online";

const UNSENDABLE: &str = "the client id or secret has a character the check cannot send";

/// What the account's networks say of one region.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Network {
    /// One of the description is in the region.
    Here,
    /// One of the description is there, and Vultr does not say in which region.
    Unsaid,
    /// None is in the region: the sentence that says what to make.
    Missing(String),
}

/// The one look-up of a network, by description and region.
pub fn network_in(networks: &[Value], description: &str, region: &str) -> Network {
    let mut elsewhere = BTreeSet::new();
    let mut unsaid = false;
    for network in networks
        .iter()
        .filter(|network| network["description"].as_str() == Some(description))
    {
        // ASSUMPTION: each network names its `region` by id, as Vultr's own Go client and the
        // OpenTofu provider read it. No real answer has been seen.
        match network["region"].as_str().filter(|at| !at.is_empty()) {
            Some(at) if at == region => return Network::Here,
            Some(at) => {
                elsewhere.insert(at);
            }
            None => unsaid = true,
        }
    }
    if unsaid {
        return Network::Unsaid;
    }
    let elsewhere = elsewhere.into_iter().collect::<Vec<_>>().join(", ");
    let (found, or) = if elsewhere.is_empty() {
        Default::default()
    } else {
        (
            format!(" (it is in {elsewhere})"),
            format!(", or choose {elsewhere}"),
        )
    };
    Network::Missing(format!(
        "no network described \"{description}\" in region {region}{found}: make one there at Vultr, with that description and a NAT gateway{or}"
    ))
}

/// One row of a pick list: an id the new-server form takes, and what tells a person which to pick.
/// Rows of one `group` come together, and the page puts the group's name above the first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub id: String,
    pub note: String,
    pub group: Option<&'static str>,
    /// Of a region of the new-server form: why no server can be made there.
    pub warning: Option<String>,
}

pub struct Vendors<'a> {
    runner: &'a Runner,
}

impl<'a> Vendors<'a> {
    pub fn new(runner: &'a Runner) -> Vendors<'a> {
        Vendors { runner }
    }

    // What curl printed. A program that cannot run says so in the runner's words; a call curl
    // failed (an HTTP error, a timeout) says `refused`, never the status or the body.
    pub(crate) fn call(
        &self,
        own: &[&str],
        url: &str,
        stdin: Secret,
        refused: &str,
    ) -> Result<Vec<u8>> {
        // `--disable` first: curl reads no ~/.curlrc of the person.
        let cmd = Cmd::new(Program::Curl)
            .arg("--disable")
            .args(FLAGS)
            .args(own)
            .arg(url)
            .stdin_secret(stdin);
        let output = self.runner.run(cmd)?;
        if output.status == 0 {
            Ok(output.stdout)
        } else {
            Err(Error::failure(refused))
        }
    }

    fn vultr_list(&self, key: &Secret, url: &str, field: &str, of: &str) -> Result<Vec<Value>> {
        let body = self.call(&["--header", "@-"], url, key.header(), VULTR_REFUSED)?;
        list(&body, field)
            .ok_or_else(|| Error::failure(format!("Vultr's answer was not a list of {of}")))
    }

    /// The account's private networks, as Vultr lists them.
    pub fn vultr_networks(&self, key: &Secret) -> Result<Vec<Value>> {
        self.vultr_list(key, VPCS, "vpcs", "networks")
    }

    /// Where the account has a network described `description`, as to `region`.
    pub fn vultr_network(&self, key: &Secret, description: &str, region: &str) -> Result<Network> {
        Ok(network_in(&self.vultr_networks(key)?, description, region))
    }

    /// The ids of the servers in the account labelled exactly `label`: the list is asked for the
    /// label, and Vultr may answer with longer labels too.
    pub fn vultr_servers_labelled(&self, key: &Secret, label: &str) -> Result<Vec<String>> {
        let url = format!("{INSTANCES}?label={label}&per_page=500");
        let servers = self.vultr_list(key, &url, "instances", "servers")?;
        Ok(servers
            .iter()
            .filter(|server| server["label"].as_str() == Some(label))
            .filter_map(|server| server["id"].as_str().map(str::to_owned))
            .collect())
    }

    /// The instance that the volume with the id `id` is on, empty when it is free; `None` when
    /// Vultr's list has no such volume.
    pub fn vultr_volume_is_on(&self, key: &Secret, id: &VendorWord) -> Result<Option<String>> {
        let url = format!("{BLOCKS}?per_page=500");
        let volumes = self.vultr_list(key, &url, "blocks", "volumes")?;
        let Some(volume) = volumes
            .iter()
            .find(|v| v["id"].as_str() == Some(id.as_str()))
        else {
            return Ok(None);
        };
        // ASSUMPTION: a free volume has an empty `attached_to_instance`, as Vultr's own Go client
        // reads it. An answer without the field says nothing, and nothing is done on it.
        let on = volume["attached_to_instance"].as_str().ok_or_else(|| {
            Error::failure("Vultr's answer does not say what the volume is attached to")
        })?;
        Ok(Some(on.to_owned()))
    }

    /// Takes the volume with the id `id` off the machine it is on, while that runs.
    ///
    /// The one call of drydock that changes something at Vultr without OpenTofu, which cannot
    /// do this: with the provider vultr 2.34.1 an empty `attached_to_instance` plans the same as
    /// none (the field is Optional and Computed), and it has no resource for an attachment. The
    /// call can only detach: it names one volume, and neither removes nor replaces it.
    ///
    /// ASSUMPTION: `live` leaves the machine running, as Vultr's documentation and its Go client
    /// say. No real server has done it yet.
    pub fn vultr_detach(&self, key: &Secret, id: &VendorWord) -> Result<()> {
        let url = format!("{BLOCKS}/{id}/detach");
        let own = [
            "--header",
            "@-",
            "--header",
            "Content-Type: application/json",
            "--data",
            r#"{"live":true}"#,
        ];
        self.call(&own, &url, key.header(), VULTR_REFUSED).map(drop)
    }

    /// Ok when Vultr's list of systems has one named `name`.
    pub fn vultr_os(&self, key: &Secret, name: &str) -> Result<()> {
        let systems = self.vultr_list(key, OS, "os", "systems")?;
        if systems
            .iter()
            .any(|system| system["name"].as_str() == Some(name))
        {
            Ok(())
        } else {
            Err(Error::failure(format!(
                "Vultr does not list the system \"{name}\""
            )))
        }
    }

    /// Vultr's regions by id, each with its city and country; an entry the form could not take
    /// (its id is not a vendor word) or that lacks a part is left out.
    pub fn vultr_regions(&self, key: &Secret) -> Result<Vec<Listed>> {
        let mut regions: Vec<Listed> = self
            .vultr_list(key, REGIONS, "regions", "regions")?
            .iter()
            .filter_map(|region| {
                let note = format!(
                    "{}, {}",
                    region["city"].as_str()?,
                    region["country"].as_str()?
                );
                listed(region, note, None)
            })
            .collect();
        regions.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(regions)
    }

    /// Ok when Vultr has a region with the id `id`, whatever else its entry says.
    pub fn vultr_region(&self, key: &Secret, id: &str) -> Result<()> {
        let regions = self.vultr_list(key, REGIONS, "regions", "regions")?;
        if regions
            .iter()
            .any(|region| region["id"].as_str() == Some(id))
        {
            Ok(())
        } else {
            Err(Error::failure(format!("Vultr has no region \"{id}\"")))
        }
    }

    /// Ok when Vultr sells a plan of any family with the id `id` in `region`.
    pub fn vultr_size(&self, key: &Secret, region: &str, id: &str) -> Result<()> {
        let plans = self.vultr_list(key, PLANS, "plans", "sizes")?;
        if plans
            .iter()
            .any(|plan| plan["id"].as_str() == Some(id) && sold_in(plan, region))
        {
            Ok(())
        } else {
            Err(Error::failure(format!(
                "Vultr has no size \"{id}\" in region {region}"
            )))
        }
    }

    /// The sizes sold in `region`, of the kinds in `KINDS`: grouped in that order, each group
    /// cheapest first, each size with its CPUs, memory, disk and monthly cost; a plan with no disk
    /// figure, or 0, has no disk part. A plan with no `locations` is taken as sold everywhere.
    /// `region` only filters the answer.
    pub fn vultr_sizes(&self, key: &Secret, region: &str) -> Result<Vec<Listed>> {
        let mut sizes: Vec<(usize, f64, Listed)> = self
            .vultr_list(key, PLANS, "plans", "sizes")?
            .iter()
            .filter(|plan| sold_in(plan, region))
            .filter_map(|plan| {
                let kind = KINDS
                    .iter()
                    .position(|(kind, _)| plan["type"].as_str() == Some(kind))?;
                let (cpus, ram) = (plan["vcpu_count"].as_u64()?, plan["ram"].as_u64()?);
                let cost = plan["monthly_cost"].as_f64()?;
                let memory = if ram % 1024 == 0 {
                    format!("{} GB", ram / 1024)
                } else {
                    format!("{ram} MB")
                };
                let disk = match plan["disk"].as_u64() {
                    Some(gb) if gb > 0 => format!(" {gb} GB disk,"),
                    _ => String::new(),
                };
                let price = if cost.fract() == 0.0 {
                    format!("{cost:.0}")
                } else {
                    format!("{cost:.2}")
                };
                let note = format!("{cpus} CPU, {memory},{disk} ${price}/month");
                Some((kind, cost, listed(plan, note, Some(KINDS[kind].1))?))
            })
            .collect();
        sizes.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| a.1.total_cmp(&b.1))
                .then_with(|| a.2.id.cmp(&b.2.id))
        });
        Ok(sizes.into_iter().map(|(_, _, size)| size).collect())
    }

    /// The tailnet's name: what follows the first dot of the first device name that has one,
    /// leaving out devices shared in from another tailnet (`isExternal`), read with a token made from the client, which is also the proof the client may read devices.
    pub fn tailnet(&self, client_id: &str, client_secret: &Secret) -> Result<Hostname> {
        let id = Secret::text(client_id.to_owned()).map_err(|_| Error::failure(UNSENDABLE))?;
        let devices = self.devices(&self.token(&id, client_secret)?)?;
        let name = devices
            .iter()
            .filter(|device| device["isExternal"].as_bool() != Some(true))
            .filter_map(|device| device["name"].as_str())
            .find_map(|name| name.split_once('.'))
            .ok_or_else(|| {
                Error::failure("Tailscale lists no device to read the tailnet name from: join a machine to the tailnet first")
            })?;
        Hostname::try_from(name.1.to_owned())
            .map_err(|_| Error::failure("Tailscale's device name is not a tailnet name"))
    }

    /// The devices Tailscale lists for the tailnet of the token's client.
    pub(crate) fn devices(&self, token: &Secret) -> Result<Vec<Value>> {
        let body = self.call(
            &["--header", "@-"],
            DEVICES,
            token.header(),
            DEVICES_REFUSED,
        )?;
        list(&body, "devices")
            .ok_or_else(|| Error::failure("Tailscale's answer was not a list of devices"))
    }

    /// A token for the OAuth client.
    pub(crate) fn token(&self, id: &Secret, client_secret: &Secret) -> Result<Secret> {
        let grant = Secret::text("client_credentials".to_owned())?;
        let body = Secret::form_body(&[
            ("client_id", id),
            ("client_secret", client_secret),
            ("grant_type", &grant),
        ])
        .map_err(|_| Error::failure(UNSENDABLE))?;
        let answer = self.call(&["--data", "@-"], TOKEN, body, TOKEN_REFUSED)?;
        serde_json::from_slice::<Value>(&answer)
            .ok()
            .and_then(|answer| answer["access_token"].as_str().map(str::to_owned))
            .and_then(|token| Secret::token(token).ok())
            .ok_or_else(|| Error::failure(TOKEN_REFUSED))
    }
}

// Whether `plan` is sold in `region`: a plan with no `locations` is taken as sold everywhere.
fn sold_in(plan: &Value, region: &str) -> bool {
    plan["locations"]
        .as_array()
        .is_none_or(|sold| sold.iter().any(|place| place.as_str() == Some(region)))
}

// The row for `entry`, when its id is one the form takes.
fn listed(entry: &Value, note: String, group: Option<&'static str>) -> Option<Listed> {
    let id = entry["id"].as_str()?;
    VendorWord::try_from(id.to_owned()).ok()?;
    Some(Listed {
        id: id.to_owned(),
        note,
        group,
        warning: None,
    })
}

// The array at `field` of a JSON object answer.
fn list(body: &[u8], field: &str) -> Option<Vec<Value>> {
    match serde_json::from_slice::<Value>(body)
        .ok()?
        .get_mut(field)?
        .take()
    {
        Value::Array(items) => Some(items),
        _ => None,
    }
}

/// One line of the checks: what was checked, and its note (ok) or its reason (failed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub what: &'static str,
    pub outcome: std::result::Result<String, String>,
}

#[derive(Debug)]
pub struct Checked {
    /// Three in this order: "Vultr network", "Vultr OS", "Tailscale"; a fourth, "Cloudflare", when
    /// a token was given.
    pub lines: Vec<Check>,
    /// `Some` exactly when the Tailscale line is ok.
    pub tailnet: Option<Hostname>,
    /// `Some` exactly when the Cloudflare line is there and ok.
    pub cloudflare: Option<Found>,
}

impl Checked {
    pub fn all_ok(&self) -> bool {
        self.lines.iter().all(|line| line.outcome.is_ok())
    }
}

pub(crate) fn line(what: &'static str, result: Result<String>) -> Check {
    Check {
        what,
        outcome: result.map_err(|error| error.message),
    }
}

/// Runs the three checks and, when a Cloudflare token was given, a fourth (at most five `curl`
/// runs, and more for a long list of zones: the device list needs the token); a failed check
/// never stops the other checks.
pub fn check_first_start(runner: &Runner, first: &FirstStart) -> Checked {
    let vendors = Vendors::new(runner);
    // Stricter than a server's plan: a network that says no region is refused here.
    let network = vendors
        .vultr_network(&first.vultr_api_key, &first.vultr_network, &first.region)
        .and_then(|found| match found {
            Network::Here => Ok(()),
            Network::Unsaid => Err(Error::failure(
                "Vultr's answer does not say which region the network is in",
            )),
            Network::Missing(why) => Err(Error::failure(why)),
        });
    let os = vendors.vultr_os(&first.vultr_api_key, VULTR_OS);
    let tailnet = vendors.tailnet(&first.tailscale_client_id, &first.tailscale_client_secret);
    let mut lines = vec![
        line(
            "Vultr network",
            network.map(|()| format!("found in region {}", first.region)),
        ),
        line("Vultr OS", os.map(|()| format!("\"{VULTR_OS}\" is listed"))),
        line(
            "Tailscale",
            tailnet
                .as_ref()
                .map(|name| format!("tailnet {name}"))
                .map_err(Error::clone),
        ),
    ];
    let mut cloudflare = None;
    if let Some(token) = &first.cloudflare {
        let (check, found) = look(&vendors, token);
        lines.push(check);
        cloudflare = found;
    }
    Checked {
        lines,
        tailnet: tailnet.ok(),
        cloudflare,
    }
}
