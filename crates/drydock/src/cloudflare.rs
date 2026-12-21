//! The Cloudflare credential: asked once at the first public address, its domains read from
//! Cloudflare with the token (every zone the token can see), kept in its own 1Password item and
//! read back from it. The token is a `Secret` all along: it reaches `curl` and `op` on standard
//! input only. The lookup of a DNS record by name is the one read an add makes before it
//! creates one.

use drydock_core::error::{Error, Result};
use drydock_core::process::{Runner, Secret};
use drydock_core::types::{NonEmpty, Zone};

use crate::op::{Field, OpClient};
use crate::vendor::{Check, Vendors, line};

/// The item's title, in the vault the client reads.
pub const ITEM: &str = "cloudflare";
/// How a refusal for want of the item begins, and what the page says when there is none.
pub const NOT_SET_UP: &str = "Cloudflare is not set up";
const TOKEN_FIELD: &str = "cloudflare api token";
const DOMAINS_FIELD: &str = "domains";
const ACCOUNT_FIELD: &str = "account";

const ZONES: &str = "https://api.cloudflare.com/client/v4/zones";
const REFUSED: &str = "Cloudflare refused the token or did not answer: check that it is an active API token with zone read, and that this Mac is online";
const EDIT: &str = "edit it in the 1Password app, or delete it there and add the address again";

const NO_ZONE: &str = "the token sees no domain in Cloudflare: give it Zone Read permission for the domains to use, and check the zones it covers";
const TWO_ACCOUNTS: &str = "the token sees domains in more than one Cloudflare account: limit the token to one account, in Cloudflare";

/// The zones a token sees and the one account that owns them.
#[derive(Debug)]
pub struct Found {
    pub domains: Vec<Zone>,
    pub account: NonEmpty,
}

/// What the engine takes: the token, the domains the token sees, and the account that owns them.
#[derive(Debug)]
pub struct Credential {
    pub token: Secret,
    /// Sorted, without duplicates, never empty.
    pub domains: Vec<Zone>,
    pub account: NonEmpty,
}

// Domains split on spaces and commas, lower-cased, sorted, without duplicates. An error says
// which word, never its text: a token can be pasted into the wrong field.
fn zones(text: &str) -> Option<std::result::Result<Vec<Zone>, usize>> {
    let words = text
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|word| !word.is_empty());
    let mut zones = Vec::new();
    for (i, word) in words.enumerate() {
        match Zone::try_from(word.to_lowercase()) {
            Ok(zone) => zones.push(zone),
            Err(_) => return Some(Err(i + 1)),
        }
    }
    zones.sort();
    zones.dedup();
    (!zones.is_empty()).then_some(Ok(zones))
}

impl Vendors<'_> {
    /// Every zone the token can read, paged, with the one account that owns them all. A token
    /// that sees no zone, or zones of two accounts, is refused: the item holds one account.
    pub fn cloudflare_zones(&self, token: &Secret) -> Result<Found> {
        let mut zones: Vec<Zone> = Vec::new();
        let mut account: Option<NonEmpty> = None;
        let mut page = 1;
        loop {
            let url = format!("{ZONES}?page={page}&per_page=50");
            let body = self.call(&["--header", "@-"], &url, token.header(), REFUSED)?;
            let answer: serde_json::Value =
                serde_json::from_slice(&body).map_err(|_| Error::failure(REFUSED))?;
            let listed = answer["result"]
                .as_array()
                .filter(|_| answer["success"] == true);
            for zone in listed.ok_or_else(|| Error::failure(REFUSED))? {
                let name = zone["name"]
                    .as_str()
                    .and_then(|name| Zone::try_from(name.to_lowercase()).ok())
                    .ok_or_else(|| Error::failure(REFUSED))?;
                let owner = zone["account"]["id"]
                    .as_str()
                    .and_then(|id| NonEmpty::try_from(id.to_owned()).ok())
                    .ok_or_else(|| Error::failure(REFUSED))?;
                if account.as_ref().is_some_and(|first| *first != owner) {
                    return Err(Error::failure(TWO_ACCOUNTS));
                }
                account = Some(owner);
                zones.push(name);
            }
            if page >= answer["result_info"]["total_pages"].as_u64().unwrap_or(1) {
                break;
            }
            page += 1;
        }
        zones.sort();
        zones.dedup();
        account
            .map(|account| Found {
                domains: zones,
                account,
            })
            .ok_or_else(|| Error::failure(NO_ZONE))
    }

    /// Whether Cloudflare holds a DNS record named `host` in `zone`.
    pub fn cloudflare_has_record(&self, token: &Secret, zone: &Zone, host: &str) -> Result<bool> {
        let refused = format!(
            "Cloudflare would not list the records of {zone}: the token needs permission to read DNS in that domain"
        );
        let list = |url: String| -> Result<Vec<serde_json::Value>> {
            let body = self.call(&["--header", "@-"], &url, token.header(), &refused)?;
            let answer: serde_json::Value =
                serde_json::from_slice(&body).map_err(|_| Error::failure(&refused))?;
            let found = answer["result"]
                .as_array()
                .filter(|_| answer["success"] == true);
            found.cloned().ok_or_else(|| Error::failure(&refused))
        };
        let zones = list(format!("{ZONES}?name={zone}"))?;
        let id = match zones.first() {
            Some(found) => found["id"]
                .as_str()
                .ok_or_else(|| Error::failure(&refused))?,
            None => return Err(unseen(zone)),
        };
        Ok(!list(format!("{ZONES}/{id}/dns_records?name={host}"))?.is_empty())
    }
}

fn unseen(domain: &Zone) -> Error {
    Error::failure(format!(
        "the token cannot see the domain {domain} in Cloudflare: check the token's zone and DNS permissions and its domain list"
    ))
}

/// How `keep` ended; the domains are the item's.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The item was made.
    Made(Vec<Zone>),
    /// The check failed, and `report` was told so; nothing was written.
    CheckFailed,
    /// The item was there before anything was asked: drydock uses it, and what was typed is not
    /// stored (a second item with the same title would make every later read ambiguous).
    AlreadyThere(Vec<Zone>),
}

/// Lists the zones the token sees, with the line the check shows for it.
pub fn look(vendors: &Vendors<'_>, token: &Secret) -> (Check, Option<Found>) {
    match vendors.cloudflare_zones(token) {
        Ok(found) => {
            let count = found.domains.len();
            let noun = if count == 1 { "domain" } else { "domains" };
            let names: Vec<&str> = found.domains.iter().map(Zone::as_str).collect();
            let note = format!("token valid; {count} {noun} found: {}", names.join(", "));
            (line("Cloudflare", Ok(note)), Some(found))
        }
        Err(error) => (line("Cloudflare", Err(error)), None),
    }
}

/// Makes the item with one write.
pub fn make(op: &OpClient, token: &Secret, found: &Found) -> Result<()> {
    let names: Vec<&str> = found.domains.iter().map(Zone::as_str).collect();
    let token = Field {
        label: TOKEN_FIELD,
        value: Some(token),
    };
    op.create_item_with_text(
        op.vault(),
        ITEM,
        &[token],
        &[
            (DOMAINS_FIELD, &names.join(" ")),
            (ACCOUNT_FIELD, found.account.as_str()),
        ],
    )
    // `op`'s own words are not shown: the template it was given holds the token.
    .map_err(|_| {
        Error::failure(format!(
            "1Password did not make the item \"{ITEM}\": check 1Password and try again"
        ))
    })?;
    Ok(())
}

/// Reads every zone the token can see, read-only; when that passes and no item is kept yet,
/// makes the item with one write.
pub fn keep(
    runner: &Runner,
    op: &OpClient,
    token: Secret,
    report: impl FnOnce(&Check),
) -> Result<Outcome> {
    if let Some(kept) = read(op)? {
        return Ok(Outcome::AlreadyThere(kept.domains));
    }
    let (check, found) = look(&Vendors::new(runner), &token);
    report(&check);
    let Some(found) = found else {
        return Ok(Outcome::CheckFailed);
    };
    make(op, &token, &found)?;
    Ok(Outcome::Made(found.domains))
}

/// The kept credential: one `op` call, the second under the unlock's approval. `None` before
/// the first public address.
pub fn read(op: &OpClient) -> Result<Option<Credential>> {
    let Some(item) = op.item(ITEM)? else {
        return Ok(None);
    };
    let lacks = |label: &str| {
        Error::failure(format!(
            "the item \"{ITEM}\" has no field \"{label}\": {EDIT}"
        ))
    };
    let domains = item.text(DOMAINS_FIELD).map_err(|_| lacks(DOMAINS_FIELD))?;
    let domains = match zones(domains) {
        Some(Ok(domains)) => domains,
        None => {
            return Err(Error::failure(format!(
                "the item \"{ITEM}\" names no domain: {EDIT}"
            )));
        }
        Some(Err(_)) => {
            return Err(Error::failure(format!(
                "the item \"{ITEM}\" has a domain that is not a name like example.test: edit it in the 1Password app"
            )));
        }
    };
    let account = item
        .text(ACCOUNT_FIELD)
        .ok()
        .and_then(|account| NonEmpty::try_from(account.to_owned()).ok())
        .ok_or_else(|| lacks(ACCOUNT_FIELD))?;
    let token = item
        .into_field(TOKEN_FIELD)
        .map_err(|_| lacks(TOKEN_FIELD))?;
    Ok(Some(Credential {
        token,
        domains,
        account,
    }))
}

/// The kept credential, or a refusal that begins `NOT_SET_UP`.
pub fn required(op: &OpClient) -> Result<Credential> {
    read(op)?.ok_or_else(|| {
        Error::failure(format!(
            "{NOT_SET_UP}: there is no item \"{ITEM}\" in vault \"{}\". Set it up on the drydock screen, in a terminal (key c on Home); nothing was asked or written.",
            op.vault()
        ))
    })
}
