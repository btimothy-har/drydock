//! 1Password Environments as drydock uses them on the Mac: listed and made, never read. What an
//! Environment holds is asked for by the server alone.
//!
//! ASSUMPTION, from the help pages of `op` 2.43.0 (a real account must confirm): `--format json`
//! prints an Environment as an object with the texts `id` and `name`, `list` prints an array of
//! them, and nothing at all when there is none.

use drydock_core::error::{Error, Result};
use drydock_core::types::{AppName, EnvironmentId, ServerName};
use serde::Deserialize;

use super::{OpClient, succeeded};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Environment {
    pub id: EnvironmentId,
    pub name: String,
}

/// The name of the Environment drydock makes for an app.
pub fn environment_name(server: &ServerName, app: &AppName) -> String {
    format!("drydock {server} {app}")
}

impl OpClient {
    /// The Environments the person can open.
    pub fn environments(&self) -> Result<Vec<Environment>> {
        let args = ["environment", "list", "--format", "json"];
        let printed = succeeded(&args, self.call(&args, &mut |_| {})?)?.stdout;
        if printed.trim_ascii().is_empty() {
            return Ok(Vec::new());
        }
        serde_json::from_slice(&printed)
            .map_err(|_| Error::failure("op environment list did not print a list of Environments"))
    }

    pub fn create_environment(&self, name: &str) -> Result<EnvironmentId> {
        let args = ["environment", "create", name, "--format", "json"];
        let printed = succeeded(&args, self.call(&args, &mut |_| {})?)?.stdout;
        serde_json::from_slice::<Environment>(&printed)
            .map(|made| made.id)
            .map_err(|_| {
                Error::failure("op environment create did not print the Environment it made")
            })
    }
}
