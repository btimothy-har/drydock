//! Where drydock keeps what it knows between runs: the settings and one row per server. The
//! engine reads and writes only through `Store`; the 1Password store and the in-memory one are
//! its two implementations.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use drydock_core::error::{Error, Result};
use drydock_core::types::ServerName;
use serde::Deserialize;

use crate::model::{ServerFile, Settings};

pub trait Store {
    /// Everything the store holds: the settings and every server's row. The state file of a
    /// server is fetched only for the servers in `want`.
    fn load(&self, want: &Want) -> Result<Snapshot>;

    fn save_settings(&self, settings: &Settings) -> Result<()>;

    /// Makes the server's row the one in `write`: its record, and its state when the write
    /// carries one. A row that is not there yet is made.
    fn write(&self, write: Write) -> Result<()>;

    /// Removes the server's row, its state with it. A row that is not there is not an error.
    fn forget(&self, server: &ServerName) -> Result<()>;
}

/// The servers whose state file `load` fetches. A plan that does not apply wants none.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Want {
    pub states: BTreeSet<ServerName>,
}

#[derive(Debug)]
pub struct Snapshot {
    /// `None` before the first start.
    pub settings: Option<Settings>,
    pub servers: BTreeMap<ServerName, ServerRow>,
}

#[derive(Debug)]
pub struct ServerRow {
    pub record: ServerFile,
    pub state_serial: u64,
    pub state_lineage: String,
    /// How many times the row was written; 1Password counts one per call.
    pub version: u32,
    /// Only for a server in `Want::states`.
    pub state: Option<StateFile>,
}

#[derive(Debug)]
pub struct Write {
    pub server: ServerName,
    pub record: ServerFile,
    /// `None` leaves the state the row holds as it is.
    pub state: Option<StateFile>,
}

/// OpenTofu's plain state of one server: the bytes exactly as OpenTofu wrote them, and the
/// `serial` and `lineage` that tell two states of one server apart. The state can hold keys,
/// so nothing prints its bytes.
pub struct StateFile {
    bytes: Vec<u8>,
    serial: u64,
    lineage: String,
}

#[derive(Deserialize)]
struct Marks {
    serial: u64,
    lineage: String,
}

impl StateFile {
    pub fn parse(bytes: Vec<u8>) -> Result<StateFile> {
        // The error names no part of the text: it can hold a key.
        let marks: Marks = serde_json::from_slice(&bytes).map_err(|_| {
            Error::failure(
                "the state is not an OpenTofu state: it has no numeric serial and no lineage",
            )
        })?;
        Ok(StateFile {
            bytes,
            serial: marks.serial,
            lineage: marks.lineage,
        })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn serial(&self) -> u64 {
        self.serial
    }

    pub fn lineage(&self) -> &str {
        &self.lineage
    }
}

impl fmt::Debug for StateFile {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "StateFile(serial {}, lineage {})",
            self.serial, self.lineage
        )
    }
}
