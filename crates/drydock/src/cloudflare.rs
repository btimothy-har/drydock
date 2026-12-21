//! The Cloudflare credential: asked once at the first public address, checked read-only
//! through `curl`, kept in its own 1Password item and read back from it. The token is a
//! `Secret` all along: it reaches `curl` and `op` on standard input only. The lookup of a DNS
//! record by name is the one read an add makes before it creates one.

use drydock_core::error::{Error, Result};
use drydock_core::process::{Runner, Secret};
use drydock_core::types::{NonEmpty, Zone};

use crate::op::{Field, OpClient};
use crate::vendor::{Check, Vendors, line};

/// The item's title, in the vault the client reads.
pub const ITEM: &str = "cloudflare";
/// What a refusal for want of the item starts with: the screen asks for the credential on it.
pub const NOT_SET_UP: &str = "Cloudflare is not set up";
const TOKEN_FIELD: &str = "cloudflare api token";
const DOMAINS_FIELD: &str = "domains";
const ACCOUNT_FIELD: &str = "account";

const ZONES: &str = "https://api.cloudflare.com/client/v4/zones";
const REFUSED: &str = "Cloudflare refused the token or did not answer: check that it is an active API token with zone read, and that this Mac is online";
const EDIT: &str = "edit it in the 1Password app, or delete it there and add the address again";

/// What the owner typed, before the check.
#[derive(Debug)]
pub struct Answers {
    pub token: Secret,
    pub domains: Vec<Zone>,
}

/// What the engine takes: the token, the named domains, and the account that owns them.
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

impl Answers {
    pub fn new(token: String, domains: &str) -> Result<Answers> {
        let token = Secret::token(token)?;
        match zones(domains) {
            None => Err(Error::failure("name at least one domain")),
            Some(Err(place)) => Err(Error::failure(format!(
                "domain {place} is not a name like example.test"
            ))),
            Some(Ok(domains)) => Ok(Answers { token, domains }),
        }
    }
}

impl Vendors<'_> {
    /// The account that owns the zone of every domain, read with the token: a zone the token
    /// cannot list is a refusal that names the domain. Stops at the first failure.
    pub fn cloudflare_account(&self, token: &Secret, domains: &[Zone]) -> Result<NonEmpty> {
        let mut found: Option<(NonEmpty, &Zone)> = None;
        for domain in domains {
            let url = format!("{ZONES}?name={domain}");
            let body = self.call(&["--header", "@-"], &url, token.header(), REFUSED)?;
            let answer: serde_json::Value =
                serde_json::from_slice(&body).map_err(|_| Error::failure(REFUSED))?;
            let zones = answer["result"]
                .as_array()
                .filter(|_| answer["success"] == true);
            let zones = zones.ok_or_else(|| Error::failure(REFUSED))?;
            let Some(zone) = zones.first() else {
                return Err(unseen(domain));
            };
            let account = zone["account"]["id"]
                .as_str()
                .and_then(|id| NonEmpty::try_from(id.to_owned()).ok())
                .ok_or_else(|| Error::failure(REFUSED))?;
            match &found {
                Some((first, first_domain)) if *first != account => {
                    return Err(Error::failure(format!(
                        "these domains are in different Cloudflare accounts: {first_domain} and {domain}; add one account's domains only"
                    )));
                }
                Some(_) => {}
                None => found = Some((account, domain)),
            }
        }
        found
            .map(|(account, _)| account)
            .ok_or_else(|| Error::failure("name at least one domain"))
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

/// How `keep` ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The item was made.
    Made,
    /// The check failed, and `report` was told so; nothing was written.
    CheckFailed,
    /// The item was there before anything was asked: drydock uses it, and what was typed is not
    /// stored (a second item with the same title would make every later read ambiguous).
    AlreadyThere,
}

/// Checks the token against every domain, read-only; when it passes and no item is kept yet,
/// makes the item with one write.
pub fn keep(
    runner: &Runner,
    op: &OpClient,
    answers: Answers,
    report: impl FnOnce(&Check),
) -> Result<Outcome> {
    if op.item(ITEM)?.is_some() {
        return Ok(Outcome::AlreadyThere);
    }
    let count = answers.domains.len();
    let account = match Vendors::new(runner).cloudflare_account(&answers.token, &answers.domains) {
        Ok(account) => {
            let noun = if count == 1 { "domain" } else { "domains" };
            report(&line(
                "Cloudflare",
                Ok(format!("token valid; {count} {noun} in your account")),
            ));
            account
        }
        Err(error) => {
            report(&line("Cloudflare", Err(error)));
            return Ok(Outcome::CheckFailed);
        }
    };
    let domains: Vec<&str> = answers.domains.iter().map(Zone::as_str).collect();
    let token = Field {
        label: TOKEN_FIELD,
        value: Some(&answers.token),
    };
    op.create_item_with_text(
        op.vault(),
        ITEM,
        &[token],
        &[
            (DOMAINS_FIELD, &domains.join(" ")),
            (ACCOUNT_FIELD, account.as_str()),
        ],
    )
    // `op`'s own words are not shown: the template it was given holds the token.
    .map_err(|_| {
        Error::failure(format!(
            "1Password did not make the item \"{ITEM}\": check 1Password and try again"
        ))
    })?;
    Ok(Outcome::Made)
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

/// The kept credential, or a refusal that begins `NOT_SET_UP`, on which the screen asks for it.
pub fn required(op: &OpClient) -> Result<Credential> {
    read(op)?.ok_or_else(|| {
        Error::failure(format!(
            "{NOT_SET_UP}: there is no item \"{ITEM}\" in vault \"{}\". Add the public address on the drydock screen, in a terminal; nothing was asked or written.",
            op.vault()
        ))
    })
}
