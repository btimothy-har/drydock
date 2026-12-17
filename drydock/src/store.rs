//! Where drydock keeps what it knows between runs: the settings and one row per server. The
//! engine reads and writes only through `Store`; the 1Password store and the in-memory one are
//! its two implementations.

use std::collections::{BTreeMap, BTreeSet};

use drydock_core::error::Result;
use drydock_core::types::ServerName;

use crate::model::{ServerFile, Settings};

pub trait Store {
    /// Everything the store holds: the settings and every server's row. The state file of a
    /// server is fetched only for the servers in `want`.
    fn load(&self, want: &Want) -> Result<Snapshot>;

    /// Makes the server's row the one in `write`: its record, and its state when the write
    /// carries one. A row that is not there yet is made, and its first write carries a state.
    fn write(&self, write: Write) -> Result<()>;

    /// Removes the server's row, its state with it. A row that is not there is not an error.
    fn forget(&self, server: &ServerName) -> Result<()>;
}

/// The servers whose state file `load` fetches. A plan that does not apply wants none.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Want {
    pub states: BTreeSet<ServerName>,
}

pub struct Snapshot {
    /// `None` before the first start.
    pub settings: Option<Settings>,
    pub servers: BTreeMap<ServerName, ServerRow>,
}

pub struct ServerRow {
    pub record: ServerFile,
    pub state_serial: u64,
    pub state_lineage: String,
    /// How many times the row was written; 1Password counts one per call.
    pub version: u32,
    /// Only for a server in `Want::states`.
    pub state: Option<StateFile>,
}

pub struct Write {
    pub server: ServerName,
    pub record: ServerFile,
    /// `None` leaves the state the row holds as it is.
    pub state: Option<StateFile>,
}

/// OpenTofu's plain state of one server: the bytes exactly as OpenTofu wrote them, and the
/// `serial` and `lineage` read from them, which tell two states of one server apart. It holds
/// keys, so it has no `Debug`: nothing prints it.
pub struct StateFile {
    pub bytes: Vec<u8>,
    pub serial: u64,
    pub lineage: String,
}
