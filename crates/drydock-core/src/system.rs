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
    /// The installed packages whose dependencies are not met. While there is one, Ubuntu's daily
    /// security updates install nothing. Not looked at while an update is under way.
    #[serde(default)]
    pub unmet: Vec<String>,
    /// The installed Tailscale; `None` when it is not there as a package.
    #[serde(default)]
    pub tailscale_version: Option<String>,
    /// The last update of Ubuntu's packages; `None` before the first.
    #[serde(default)]
    pub ubuntu: Option<UbuntuStep>,
    /// The last step that was to move Tailscale; `None` before the first.
    #[serde(default)]
    pub tailscale: Option<TailscaleStep>,
}

/// Where the update of Ubuntu's packages stands. It comes before the Tailscale step in a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UbuntuStep {
    pub stage: UbuntuStage,
    /// Why it failed.
    pub why: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UbuntuStage {
    /// Nothing is touched yet.
    Preparing,
    Updating,
    /// Ended: the packages are current, and some were not before.
    Updated,
    /// Ended: every package was current.
    Unchanged,
    /// Ended: some packages may be updated and others not.
    Failed,
}

impl UbuntuStage {
    pub fn ended(self) -> bool {
        matches!(
            self,
            UbuntuStage::Updated | UbuntuStage::Unchanged | UbuntuStage::Failed
        )
    }
}

/// What `system packages` answers: what an update of Ubuntu's packages would change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageList {
    pub version: WireVersion,
    pub packages: Vec<PackageChange>,
    /// dpkg was cut off before: the update has something to repair, whatever `packages` says.
    pub unfinished: bool,
    /// Packages that apt would have to remove: for good, for what they depend on cannot be
    /// installed, or for a moment, for they conflict with another's new version. No package is
    /// updated while there is one, so `packages` is empty then.
    pub blocked_by: Vec<String>,
    /// Why the list may be old: a repository that could not be asked.
    pub stale: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageChange {
    pub name: String,
    /// `None` for a package that is new on the server.
    pub from: Option<String>,
    pub to: String,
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
