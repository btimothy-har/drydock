//! The state the server keeps in `STATE_FILE`.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::files;
use crate::types::*;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub version: StateVersion,
    /// Read and written back as it is: older programs require the field. Nothing uses it.
    #[serde(deserialize_with = "required")]
    pub vault: Option<VaultName>,
    pub drydock_commit: CommitSha,
    #[serde(deserialize_with = "required")]
    pub cloudflare_hash: Option<CloudflareHash>,
    /// What the tunnel was last restarted for (the cloudflared in use and the unit's text);
    /// the restart is due when it differs from what is wanted. A file without it is `None`.
    #[serde(default)]
    pub tunnel_applied: Option<String>,
    pub apps: BTreeMap<AppName, StateApp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateApp {
    pub uid: Uid,
    /// As `vault`: kept for older programs, and not used.
    #[serde(deserialize_with = "required")]
    pub secrets_item: Option<ItemTitle>,
    /// The 1Password Environment of the app's secrets. It is written only for an app that has
    /// one, so the file of a server without secrets is one that older programs read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<EnvironmentId>,
    pub private: Vec<PrivateRoute>,
    pub retired: bool,
}

/// A private route as the server keeps it under its app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrivateRoute {
    pub name: ServiceName,
    pub port: Port,
}

/// The state's format version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct StateVersion;

impl TryFrom<u32> for StateVersion {
    type Error = String;

    fn try_from(n: u32) -> Result<Self, String> {
        if n == 1 {
            Ok(StateVersion)
        } else {
            Err(format!("version {n}: only 1 is known"))
        }
    }
}

impl From<StateVersion> for u32 {
    fn from(_: StateVersion) -> u32 {
        1
    }
}

impl State {
    pub fn parse(json: &str) -> Result<Self> {
        Ok(serde_json::from_str(json)?)
    }

    /// The state at `path`: `None` when there is no file yet. A file that cannot be read or
    /// parsed is an error naming it, so text that is not JSON is never taken for a fresh server.
    pub fn load(path: &Path) -> Result<Option<State>> {
        let Some(json) = files::read_optional(path)? else {
            return Ok(None);
        };
        State::parse(&json)
            .map(Some)
            .map_err(|e| Error::failure(format!("{}: {e}", path.display())))
    }

    pub fn to_json(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(self)? + "\n")
    }

    /// Replaces the file at `path` whole, readable by everyone, by rename.
    pub fn save(&self, path: &Path) -> Result<()> {
        files::write_atomic(path, self.to_json()?.as_bytes(), 0o644, 0o755)
    }
}
