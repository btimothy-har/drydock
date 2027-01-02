//! The first start: what a person gives to set drydock up for the first time, and the two
//! writes that make it so once the vendors accept it.

use drydock_core::error::{Error, Result};
use drydock_core::process::{Runner, Secret};
use drydock_core::types::Hostname;
use serde_json::json;

use crate::cloudflare;
use crate::model::Settings;
use crate::op::{Field, Item, OPERATOR_FIELDS, OPERATOR_ITEM, OpClient, SSH_KEY_ITEM};
use crate::store::{Store, Want};
use crate::tofu;
use crate::vendor::{Check, VULTR_OS, check_first_start};

/// The size the first settings hold until a person changes it. The region is asked for.
pub const DEFAULT_SIZE: &str = "vc2-1c-2gb";
const TAG_SERVER: &str = "tag:drydock-server";
const TAG_APP: &str = "tag:drydock-app";

/// The values the first start asks for. Vultr's key, Tailscale's secret and Cloudflare's token
/// are secrets; the rest name things in the vendors' consoles, and `region` is Vultr's id of the
/// default region. Without a Cloudflare token there is no Cloudflare.
#[derive(Debug)]
pub struct FirstStart {
    pub vultr_api_key: Secret,
    pub region: String,
    pub vultr_network: String,
    pub tailscale_client_id: String,
    pub tailscale_client_secret: Secret,
    pub cloudflare: Option<Secret>,
}

/// The first start: the vendors' read-only checks, which `report` hears once; when every one
/// is ok, the first settings, the SSH Key item that holds the admin key, the Cloudflare item
/// when a token was given and, last, the operator item, in a vault that is already there. The
/// operator item is what says drydock is set up, so a start that stops before it leaves none:
/// the next one completes the start (the settings are written again, an SSH Key item or a
/// Cloudflare item already there is kept), and only a vault that already holds the operator
/// item is refused. `Ok(None)`: a check failed and nothing was written.
pub fn first_start(
    runner: &Runner,
    op: &OpClient,
    store: &dyn Store,
    first: &FirstStart,
    report: impl FnOnce(&[Check]),
) -> Result<Option<()>> {
    tofu::require_installed(runner)?;
    let checked = check_first_start(runner, first);
    report(&checked.lines);
    let ok = checked.all_ok();
    let Some(tailnet) = checked.tailnet.filter(|_| ok) else {
        return Ok(None);
    };
    let settings = first_settings(&tailnet, &first.vultr_network, &first.region)?;
    let titles = items_of_a_vault_that_is_not_set_up(op)?;
    store.load(&Want::default())?;
    store.save_settings(&settings)?;
    if !titles.iter().any(|title| title == SSH_KEY_ITEM) {
        op.create_ssh_key_item()?;
    }
    if let (Some(token), Some(_)) = (&first.cloudflare, &checked.cloudflare)
        && !titles.iter().any(|title| title == cloudflare::ITEM)
    {
        cloudflare::make(op, token)?;
    }

    let client_id = Secret::text(first.tailscale_client_id.clone())?;
    let values = [
        &first.vultr_api_key,
        &client_id,
        &first.tailscale_client_secret,
    ];
    let fields: Vec<Field> = OPERATOR_FIELDS
        .iter()
        .zip(values)
        .map(|(label, value)| Field {
            label,
            value: Some(value),
        })
        .collect();
    op.create_item(op.vault(), OPERATOR_ITEM, &fields)?;
    Ok(Some(()))
}

/// The operator item, or why drydock is not set up in this vault yet.
pub fn read_item(op: &OpClient) -> Result<Item> {
    op.operator_item(|_| {})?.ok_or_else(|| {
        Error::failure(format!(
            "there is no operator item in vault {}: the first start has not been done (run drydock with no arguments to do it)",
            op.vault()
        ))
    })
}

fn first_settings(tailnet: &Hostname, network: &str, region: &str) -> Result<Settings> {
    Settings::parse(
        &json!({
            "tailnet": tailnet.as_str(),
            "tags": {"server": TAG_SERVER, "app": TAG_APP},
            "vultr": {"network": network, "os": VULTR_OS},
            "defaults": {"region": region, "size": DEFAULT_SIZE},
        })
        .to_string(),
    )
}

// `op item create` makes a second item of one title, and then no read of the operator item
// works: the vault is looked at for the item before anything is written. A vault that is not
// there stops the start here, with what `op` says of it. The titles are what the vault holds.
fn items_of_a_vault_that_is_not_set_up(op: &OpClient) -> Result<Vec<String>> {
    let vault = op.vault();
    let titles = op.items(vault)?;
    if titles.iter().any(|title| title == OPERATOR_ITEM) {
        return Err(Error::failure(format!(
            "the item \"{OPERATOR_ITEM}\" is already in vault {vault}, so drydock is set up there; to set it up again, delete that item in 1Password first"
        )));
    }
    Ok(titles)
}
