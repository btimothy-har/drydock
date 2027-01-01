//! The Mac-to-server exchange: one request in on standard input, one result out. It carries
//! the apps wanted and, when asked, tokens; it carries no route or hostname, because
//! OpenTofu makes the addresses.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::process::Secret;
use crate::types::*;

/// The version of every drydock JSON document (the exchange, the files).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct WireVersion;

impl TryFrom<u32> for WireVersion {
    type Error = String;

    fn try_from(n: u32) -> Result<Self, String> {
        if n == 1 {
            Ok(WireVersion)
        } else {
            Err(format!("version {n}: only 1 is known"))
        }
    }
}

impl From<WireVersion> for u32 {
    fn from(_: WireVersion) -> u32 {
        1
    }
}

/// A token in a request. It is serialised as the plain string the server reads, and never
/// printed: it has no `Display` and its `Debug` hides the value.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct WireToken(String);

impl TryFrom<String> for WireToken {
    type Error = String;

    fn try_from(value: String) -> Result<Self, String> {
        Secret::token(value.clone())
            .map(|_| WireToken(value))
            .map_err(|e| e.message)
    }
}

impl WireToken {
    /// A token held as a `Secret`, made ready to go in a request. The error never repeats it.
    pub fn from_secret(secret: &Secret) -> Result<WireToken> {
        let text = String::from_utf8_lossy(secret.as_bytes()).into_owned();
        WireToken::try_from(text).map_err(Error::failure)
    }
}

impl From<WireToken> for String {
    fn from(token: WireToken) -> String {
        token.0
    }
}

impl fmt::Debug for WireToken {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("WireToken(..)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: WireVersion,
    pub apps: BTreeMap<AppName, RequestApp>,
    #[serde(deserialize_with = "required")]
    pub tunnel_token: Option<WireToken>,
    /// The volume attached to this server, when it has one.
    #[serde(deserialize_with = "required")]
    pub storage: Option<RequestStorage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestStorage {
    pub volume: VolumeName,
    /// The serial of the volume's disk: the provider's `mount_id`.
    pub serial: DiskSerial,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestApp {
    pub login_key: DeployKey,
    pub port: Port,
    /// The private name `tailscale serve` is given for the port.
    #[serde(deserialize_with = "required")]
    pub private: Option<ServiceName>,
    /// The services of the app, each with an address of its own beside the app's.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub services: BTreeMap<ServiceLabel, RequestService>,
    /// The 1Password Environment the app's secrets are in.
    #[serde(deserialize_with = "required")]
    pub environment: Option<EnvironmentId>,
    /// A token that can read the Environment. Null leaves the one the server holds.
    #[serde(deserialize_with = "required")]
    pub environment_token: Option<WireToken>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestService {
    pub port: Port,
    /// As an app's.
    #[serde(deserialize_with = "required")]
    pub private: Option<ServiceName>,
}

impl RequestApp {
    /// The port and the private name of each address of the app, its own first.
    pub fn addresses(&self) -> impl Iterator<Item = (Port, Option<&ServiceName>)> {
        let services = self.services.values();
        std::iter::once((self.port, self.private.as_ref()))
            .chain(services.map(|service| (service.port, service.private.as_ref())))
    }
}

impl Request {
    /// Reads a request; two apps that share a port or a private name are refused naming both. The
    /// addresses of one app may share a port.
    pub fn parse(json: &str) -> Result<Self> {
        let request: Request = serde_json::from_str(json)?;
        let mut ports = BTreeMap::new();
        let mut names = BTreeMap::new();
        for (app, wanted) in &request.apps {
            for (port, private) in wanted.addresses() {
                if let Some(first) = ports.insert(port, app).filter(|first| *first != app) {
                    return Err(Error::failure(format!(
                        "apps {first} and {app} both use port {port}"
                    )));
                }
                if let Some(name) = private
                    && let Some(first) = names.insert(name, app)
                {
                    return Err(Error::failure(format!(
                        "apps {first} and {app} both use the private name {name}"
                    )));
                }
            }
        }
        Ok(request)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Did {
    Created,
    Changed,
    Removed,
    Unchanged,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    pub version: WireVersion,
    pub steps: Vec<DoneStep>,
    pub notes: Vec<String>,
    #[serde(deserialize_with = "required")]
    pub failed: Option<Failure>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DoneStep {
    pub step: StepName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppName>,
    pub did: Did,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<Uid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Failure {
    pub step: StepName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppName>,
    pub message: String,
}

impl Outcome {
    pub fn parse(json: &str) -> Result<Self> {
        Ok(serde_json::from_str(json)?)
    }
}
