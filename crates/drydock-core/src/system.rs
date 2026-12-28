//! What a server says of itself as a machine: the answer of `drydock-server system status`. A
//! field that a reader does not know is left out of its reading, not refused, so that drydock can
//! ask a server that holds a newer program.

use serde::{Deserialize, Serialize};

use crate::request::WireVersion;
use crate::types::TailscaleVersion;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemStatus {
    pub version: WireVersion,
    pub restart: Restart,
    /// The last step that was to move Tailscale; `None` before the first.
    #[serde(default)]
    pub tailscale: Option<TailscaleStep>,
}

/// Where the step that moves Tailscale to the version `to` stands. The server keeps it in a file,
/// written before each thing the step does, so that a step cut off anywhere is gone on with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TailscaleStep {
    pub to: TailscaleVersion,
    /// The version the server had before, once it was looked at.
    pub from: Option<String>,
    pub stage: Stage,
    /// Why the old version was put back, or nothing was changed.
    pub why: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Stage {
    /// Nothing installed is touched yet.
    Preparing,
    Installing,
    /// The new version is installed; whether the server is back on the tailnet is looked at.
    Checking,
    /// The server is back by its own account, and waits for drydock to say that it logged in.
    Waiting,
    /// drydock said so.
    Kept,
    /// The old version is being put back.
    Restoring,
    /// Ended: the new version runs.
    Updated,
    /// Ended: the server had this version.
    Unchanged,
    /// Ended: the server has a newer version, which is left as it is.
    Newer,
    /// Ended: the old version runs again.
    Restored,
    /// Ended: nothing installed was touched.
    Failed,
}

impl Stage {
    pub fn ended(self) -> bool {
        matches!(
            self,
            Stage::Updated | Stage::Unchanged | Stage::Newer | Stage::Restored | Stage::Failed
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restart {
    pub due: bool,
    /// What asks for it, as far as the server knows.
    pub packages: Vec<String>,
}
