//! What a server says of itself as a machine: the answer of `drydock-server system status`. A
//! field that a reader does not know is left out of its reading, not refused, so that drydock can
//! ask a server that holds a newer program.

use serde::{Deserialize, Serialize};

use crate::request::WireVersion;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemStatus {
    pub version: WireVersion,
    pub restart: Restart,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restart {
    pub due: bool,
    /// What asks for it, as far as the server knows.
    pub packages: Vec<String>,
}
