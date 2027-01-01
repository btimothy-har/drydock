//! Tailscale's device API through `curl`, with a token made from the operator's OAuth client:
//! the machines of a name that carry the servers' tag, the removal of one, and the read of the
//! tailnet's Services.

use drydock_core::error::{Error, Result};
use drydock_core::process::{Runner, Secret};
use serde_json::Value;

use crate::vendor::Vendors;

const DEVICE: &str = "https://api.tailscale.com/api/v2/device";
const SERVICES: &str = "https://api.tailscale.com/api/v2/tailnet/-/services";
const SERVICES_REFUSED: &str = "Tailscale would not list this tailnet's Tailscale Services: a private address needs them and an OAuth client that may read them; a public address alone needs neither";
const DELETE_REFUSED: &str = "Tailscale refused to remove the machine or did not answer: the client needs the scope \"devices:core\" with write access, and this Mac must be online";

/// A machine as Tailscale lists it: its id (what a removal is asked with) and its full name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
}

pub struct Client<'a> {
    vendors: Vendors<'a>,
    client_id: &'a Secret,
    client_secret: &'a Secret,
}

impl<'a> Client<'a> {
    pub fn new(runner: &'a Runner, client_id: &'a Secret, client_secret: &'a Secret) -> Client<'a> {
        Client {
            vendors: Vendors::new(runner),
            client_id,
            client_secret,
        }
    }

    /// The machines of the client's tailnet that carry `tag` (the servers' tag in the settings),
    /// are not shared in from another tailnet and have the host name `name`. The host name is
    /// what drydock gives a machine when it joins; a rename in the console changes the full name,
    /// and Tailscale adds a number to the full name of a second machine of the same name, so
    /// the full name could name another server's machine.
    pub fn find(&self, name: &str, tag: &str) -> Result<Vec<Device>> {
        let token = self.vendors.token(self.client_id, self.client_secret)?;
        self.vendors
            .devices(&token)?
            .iter()
            .filter(|device| device["isExternal"].as_bool() != Some(true))
            .filter(|device| {
                device["tags"]
                    .as_array()
                    .is_some_and(|tags| tags.iter().any(|t| t.as_str() == Some(tag)))
            })
            .filter(|device| device["hostname"].as_str() == Some(name))
            .map(device_of)
            .collect()
    }

    /// Removes the machine `id` from the tailnet.
    pub fn delete(&self, id: &str) -> Result<()> {
        // The id is a path element of the call.
        if id.is_empty()
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(Error::failure(
                "a device id may hold only letters, digits, - and _",
            ));
        }
        let token = self.vendors.token(self.client_id, self.client_secret)?;
        self.vendors
            .call(
                &["--request", "DELETE", "--header", "@-"],
                &format!("{DEVICE}/{id}"),
                token.header(),
                DELETE_REFUSED,
            )
            .map(|_| ())
    }

    /// Whether the tailnet holds a Service named `name`.
    pub fn has_service(&self, name: &str) -> Result<bool> {
        let token = self.vendors.token(self.client_id, self.client_secret)?;
        let body = self.vendors.call(
            &["--header", "@-"],
            SERVICES,
            token.header(),
            SERVICES_REFUSED,
        )?;
        let answer: Value =
            serde_json::from_slice(&body).map_err(|_| Error::failure(SERVICES_REFUSED))?;
        let listed = ["vipServices", "services"]
            .iter()
            .find_map(|key| answer[key].as_array())
            .ok_or_else(|| Error::failure(SERVICES_REFUSED))?;
        Ok(listed.iter().any(|service| {
            let listed = service["name"].as_str().unwrap_or_default();
            listed.strip_prefix("svc:").unwrap_or(listed) == name
        }))
    }
}

// The preferred id is the node id; the numeric one is the legacy name for the same call.
fn device_of(device: &Value) -> Result<Device> {
    let id = ["nodeId", "id"]
        .iter()
        .find_map(|key| device[key].as_str().filter(|id| !id.is_empty()))
        .ok_or_else(|| Error::failure("Tailscale's list names a device without an id"))?;
    Ok(Device {
        id: id.to_owned(),
        name: device["name"].as_str().unwrap_or_default().to_owned(),
    })
}
