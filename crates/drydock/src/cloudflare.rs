//! The Cloudflare credential: the token, made into its own 1Password item by the first start or
//! by the Cloudflare page (Enter on the screen's Cloudflare row). The domains and the account are
//! not kept: they are asked of Cloudflare with the token (every zone the token can see) whenever
//! they are needed, and an answer is held in memory for a few minutes. The token is a `Secret`
//! all along: it reaches `curl` and `op` on standard input only. The lookup of a DNS record by
//! name is the one read an add makes before it creates one.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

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

const ZONES: &str = "https://api.cloudflare.com/client/v4/zones";
const REFUSED: &str = "Cloudflare refused the token or did not answer: check that it is an active API token with zone read, and that this Mac is online";

const NO_ZONE: &str = "the token sees no domain in Cloudflare: give it Zone Read permission for the domains to use, and check the zones it covers";
const TWO_ACCOUNTS: &str = "the token sees domains in more than one Cloudflare account: limit the token to one account, in Cloudflare";

/// How long an answer of Cloudflare is held in memory.
const TTL: Duration = Duration::from_secs(5 * 60);

/// The zones a token sees and the one account that owns them.
#[derive(Debug, Clone)]
pub struct Found {
    pub domains: Vec<Zone>,
    pub account: NonEmpty,
}

/// What the engine takes: the token, and the domains and the account Cloudflare says it sees.
#[derive(Debug)]
pub struct Credential {
    pub token: Secret,
    /// Sorted, without duplicates, never empty.
    pub domains: Vec<Zone>,
    pub account: NonEmpty,
}

/// The last answer of Cloudflare about a token, held in memory only. A handle: clones share the
/// answer. It is not kept per token, since a token cannot be compared; `fresh` is for the one
/// who must see what the token sees now, and `forget` for whoever replaces the token. Two asks
/// that miss at the same time each go to Cloudflare.
#[derive(Clone)]
pub struct Zones {
    ttl: Duration,
    kept: Arc<Mutex<Option<(Instant, Found)>>>,
}

impl Default for Zones {
    fn default() -> Zones {
        Zones::with_ttl(TTL)
    }
}

impl Zones {
    pub fn with_ttl(ttl: Duration) -> Zones {
        Zones {
            ttl,
            kept: Arc::default(),
        }
    }

    /// The kept answer when it is younger than the ttl, else what Cloudflare says now.
    pub fn get(&self, vendors: &Vendors<'_>, token: &Secret) -> Result<Found> {
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((at, found)) = &*kept
            && at.elapsed() < self.ttl
        {
            return Ok(found.clone());
        }
        drop(kept);
        self.fresh(vendors, token)
    }

    /// What Cloudflare says now, which is kept. A refusal is not kept.
    pub fn fresh(&self, vendors: &Vendors<'_>, token: &Secret) -> Result<Found> {
        let found = vendors.cloudflare_zones(token)?;
        *self.kept.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((Instant::now(), found.clone()));
        Ok(found)
    }

    /// Drops the kept answer: it was given for a token that is no longer the one in use.
    pub fn forget(&self) {
        *self.kept.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

impl Vendors<'_> {
    /// Every zone the token can read, paged, with the one account that owns them all. A token
    /// that sees no zone, or zones of two accounts, is refused: a plan takes the one account that owns the domains.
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
            None => {
                return Err(Error::failure(format!(
                    "the token cannot see the domain {zone} in Cloudflare: check the token's zone and DNS permissions and its domain list"
                )));
            }
        };
        Ok(!list(format!("{ZONES}/{id}/dns_records?name={host}"))?.is_empty())
    }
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

/// Makes the item, which holds the token only, with one write.
pub fn make(op: &OpClient, token: &Secret) -> Result<()> {
    let token = Field {
        label: TOKEN_FIELD,
        value: Some(token),
    };
    op.create_item(op.vault(), ITEM, &[token])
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
    if read(op)?.is_some() {
        return Ok(Outcome::AlreadyThere);
    }
    let (check, found) = look(&Vendors::new(runner), &token);
    report(&check);
    if found.is_none() {
        return Ok(Outcome::CheckFailed);
    }
    make(op, &token)?;
    Ok(Outcome::Made)
}

/// The kept token: one `op` call, the second under the unlock's approval. `None` while the item
/// is not made, by the first start or by the Cloudflare page (Enter on the screen's Cloudflare
/// row). Fields the item has besides the token are not looked at.
pub fn read(op: &OpClient) -> Result<Option<Secret>> {
    let Some(item) = op.item(ITEM)? else {
        return Ok(None);
    };
    item.into_field(TOKEN_FIELD).map(Some).map_err(|_| {
        Error::failure(format!(
            "the item \"{ITEM}\" has no field \"{TOKEN_FIELD}\": edit it in the 1Password app, or delete it there and set Cloudflare up again on the drydock screen's Cloudflare row"
        ))
    })
}

/// The kept token, or a refusal that begins `NOT_SET_UP`.
pub fn required(op: &OpClient) -> Result<Secret> {
    read(op)?.ok_or_else(|| {
        Error::failure(format!(
            "{NOT_SET_UP}: there is no item \"{ITEM}\" in vault \"{}\". Set it up on the drydock screen, in a terminal (Enter on the Cloudflare row); nothing was asked or written.",
            op.vault()
        ))
    })
}

/// What a plan with a public address takes: the token, and what Cloudflare says it sees, from
/// `zones` when that holds an answer younger than its ttl. Cloudflare not answering is a refusal
/// here, before anything changes.
pub fn credential(op: &OpClient, vendors: &Vendors<'_>, zones: &Zones) -> Result<Credential> {
    let token = required(op)?;
    let found = zones.get(vendors, &token)?;
    Ok(Credential {
        token,
        domains: found.domains,
        account: found.account,
    })
}
