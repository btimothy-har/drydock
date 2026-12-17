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
    #[serde(deserialize_with = "required")]
    pub secrets_item: Option<ItemTitle>,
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

/// The state's format version: 1 is the only one.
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

    /// The state at `path`: `None` when there is no file yet, or when the file is a JSON
    /// object drydock did not write (no `version`): the accounts are then adopted as after a
    /// lost state. A file that cannot be read or parsed is an error naming it, so text that
    /// is not JSON is never taken for a fresh server.
    pub fn load(path: &Path) -> Result<Option<State>> {
        let Some(json) = files::read_optional(path)? else {
            return Ok(None);
        };
        State::parse_stored(&json).map_err(|e| Error::failure(format!("{}: {e}", path.display())))
    }

    /// The state in `json` as `load` reads a file: `None` for a JSON object drydock did not
    /// write (no `version`). A file from the first server, which kept the vault by id, is
    /// refused with the edit that keeps its records: the ids there are no names, so nothing
    /// is converted on the way in.
    pub fn parse_stored(json: &str) -> Result<Option<State>> {
        let value: serde_json::Value = serde_json::from_str(json)?;
        if value.is_object() && value.get("version").is_none() {
            return Ok(None);
        }
        if value.get("vault_id").is_some() {
            return Err(Error::failure(
                "an older drydock-server wrote this file (it has `vault_id`); edit it, keeping every record: replace the `vault_id` line by `\"vault\": null` and set each app's `secrets_item` to null; the next apply sets both from the request",
            ));
        }
        State::parse(json).map(Some)
    }

    pub fn to_json(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(self)? + "\n")
    }

    /// Replaces the file at `path` whole, readable by everyone, by rename.
    pub fn save(&self, path: &Path) -> Result<()> {
        files::write_atomic(path, self.to_json()?.as_bytes(), 0o644, 0o755)
    }
}
