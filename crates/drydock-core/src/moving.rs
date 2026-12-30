//! Where the move of a server's `/data` to another volume stands: the answer of
//! `drydock-server move status`. A field that a reader does not know is left out of its reading,
//! not refused, as in `system`.

use serde::{Deserialize, Serialize};

use crate::request::{RequestStorage, WireVersion};
use crate::types::AppName;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveStatus {
    pub version: WireVersion,
    /// The last move; `None` before the first.
    pub step: Option<MoveStep>,
    /// The new volume is mounted at `/data` and the old one is mounted nowhere: only then may the
    /// old one be taken off the server.
    pub old_may_leave: bool,
    /// How far the copy or the comparison is, in bytes, as near as the disks tell.
    #[serde(default)]
    pub progress: Option<Progress>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub done: u64,
    pub of: u64,
}

/// The server keeps it in a file, written before each thing the move does, so that a move cut off
/// anywhere is gone on with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveStep {
    pub from: RequestStorage,
    pub to: RequestStorage,
    pub stage: MoveStage,
    /// The filesystem the move made on the new volume.
    #[serde(default)]
    pub uuid: Option<String>,
    /// The apps whose user managers ran, or start with the server, before they were stopped.
    #[serde(default)]
    pub managers: Vec<AppName>,
    /// The containers that ran before the apps were stopped.
    #[serde(default)]
    pub ran: Vec<Container>,
    /// Those of them that did not run again.
    #[serde(default)]
    pub not_back: Vec<Container>,
    /// What the new disk had read, in sectors, when the comparison began.
    #[serde(default)]
    pub compared_from: Option<u64>,
    /// Why the move gave up; or, after the switch, what it is still trying to get past.
    #[serde(default)]
    pub why: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Container {
    pub app: AppName,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MoveStage {
    /// Nothing is changed yet.
    Preparing,
    /// The new disk was seen empty, and is being formatted.
    Formatting,
    /// The first copy, while the apps run.
    Copying,
    /// The apps are being stopped. From here to `Starting` they are down.
    Stopping,
    /// What changed since the first copy is copied.
    LastCopy,
    Comparing,
    /// Old and new are the same; `/data` is given the new volume.
    Switching,
    /// The new volume is at `/data` and the apps start on it: the old one is out of date.
    Starting,
    /// Ended: everything is on the new volume.
    Moved,
    /// Ended: the old volume is at `/data` as before.
    Failed,
}

impl MoveStage {
    pub fn ended(self) -> bool {
        matches!(self, MoveStage::Moved | MoveStage::Failed)
    }

    /// Whether the move keeps the apps stopped.
    pub fn apps_down(self) -> bool {
        matches!(
            self,
            MoveStage::Stopping
                | MoveStage::LastCopy
                | MoveStage::Comparing
                | MoveStage::Switching
                | MoveStage::Starting
        )
    }
}
