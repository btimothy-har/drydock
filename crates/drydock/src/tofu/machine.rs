//! What the recipe needs to make one server's machine.

use drydock_core::error::{Error, Result};
use drydock_core::types::ServerName;

use super::Inputs;
use crate::op::Item;

// The operator item's field behind each environment variable `tofu` reads. The admin key
// is the private half of the login key and goes nowhere near `tofu`; only the public half does.
const CREDENTIALS: [(&str, &str); 3] = [
    ("VULTR_API_KEY", "vultr api key"),
    ("TAILSCALE_OAUTH_CLIENT_ID", "tailscale client id"),
    ("TAILSCALE_OAUTH_CLIENT_SECRET", "tailscale client secret"),
];
const PUBLIC_KEY_FIELD: &str = "admin public key";
const PUBLIC_KEY_START: &str = "ssh-ed25519 ";

/// What distinguishes one server's machine: the values of the description's variables.
pub struct Machine<'a> {
    pub name: &'a ServerName,
    pub region: &'a str,
    pub size: &'a str,
    pub image: &'a str,
    pub network: &'a str,
    /// Whether the recipe looks the network up by the region too.
    pub network_by_region: bool,
    pub tag: &'a str,
}

/// The variables as arguments and the operator item's credentials as environment secrets.
pub fn inputs<'a>(machine: &Machine, item: &'a Item) -> Result<Inputs<'a>> {
    let vars = vec![
        ("server_name", machine.name.to_string()),
        ("region", machine.region.to_owned()),
        ("plan", machine.size.to_owned()),
        ("os_name", machine.image.to_owned()),
        ("network_description", machine.network.to_owned()),
        ("network_by_region", machine.network_by_region.to_string()),
        ("tailscale_tag", machine.tag.to_owned()),
    ];
    let mut secrets = CREDENTIALS
        .iter()
        .map(|(variable, label)| Ok((*variable, item.field(label)?)))
        .collect::<Result<Vec<_>>>()?;
    // Whatever the item holds, a private key must never be taken for the public one.
    let public = item.field(PUBLIC_KEY_FIELD)?;
    if !public.is_line_starting(PUBLIC_KEY_START) {
        return Err(Error::failure(format!(
            "the item's \"{PUBLIC_KEY_FIELD}\" must be one line starting with \"{PUBLIC_KEY_START}\""
        )));
    }
    secrets.push(("TF_VAR_admin_ssh_public_key", public));
    Ok(Inputs {
        vars,
        secrets,
        rendered: Vec::new(),
    })
}
