//! Where drydock keeps what it knows between runs: the settings and one row per server. The
//! engine reads and writes only through `Store`; the 1Password store and the in-memory one are
//! its two implementations.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use drydock_core::error::{Error, Result};
use drydock_core::process::Secret;
use drydock_core::types::ServerName;
use serde::Deserialize;

use crate::model::{ServerFile, Settings};

mod memory;
mod one_password;

pub use memory::MemoryStore;
pub use one_password::OnePasswordStore;

/// What both stores say to the write of a server that has no row yet and carries no state.
const FIRST_WRITE_NEEDS_A_STATE: &str = "the first write of a server carries its state";

/// What both stores say to the first write of a server while no settings are saved: in
/// 1Password a server's URL names the tailnet, which only the settings hold.
const SETTINGS_BEFORE_SERVERS: &str = "the settings are saved before a server is written";

/// What both stores say to a write before the first load.
const LOAD_BEFORE_WRITING: &str = "load the store before writing to it";

pub trait Store {
    /// Everything the store holds: the settings and every server's row. The state file of a
    /// server is fetched only for the servers in `want`.
    fn load(&self, want: &Want) -> Result<Snapshot>;

    /// Makes the server's row the one in `write`: its record, and its state when the write
    /// carries one. A row that is not there yet is made, and its first write carries a state.
    /// A store is loaded before it is written: what it knows of the rows comes from the load.
    fn write(&self, write: Write) -> Result<()>;

    /// Makes `settings` the settings the store holds, the first start's write included. Like
    /// `write`, only after a load.
    fn save_settings(&self, settings: &Settings) -> Result<()>;

    /// Removes the server's row, its state with it. A row that is not there is not an error.
    /// Like `write`, only after a load, and only a row the store itself loaded or wrote: an item
    /// of the same title that the load did not see as drydock's own is left alone.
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

/// OpenTofu's plain state of one server: the text exactly as OpenTofu wrote it, and the
/// `serial` and `lineage` read from it, which tell two states of one server apart. It holds
/// keys, so nothing prints it.
#[derive(Clone)]
pub struct StateFile {
    text: String,
    serial: u64,
    lineage: String,
}

impl StateFile {
    /// The error says nothing of what the bytes hold.
    pub fn parse(bytes: Vec<u8>) -> Result<StateFile> {
        #[derive(Deserialize)]
        struct Marks {
            serial: u64,
            lineage: String,
        }
        let not_a_state = || {
            Error::failure(
                "the state is not an OpenTofu state: it is not JSON text with a numeric serial and a lineage",
            )
        };
        let text = String::from_utf8(bytes).map_err(|_| not_a_state())?;
        let marks: Marks = serde_json::from_str(&text).map_err(|_| not_a_state())?;
        Ok(StateFile {
            text,
            serial: marks.serial,
            lineage: marks.lineage,
        })
    }

    pub fn bytes(&self) -> &[u8] {
        self.text.as_bytes()
    }

    /// The state as a value that reaches a child only as a file.
    pub fn secret(&self) -> Secret {
        Secret::text(self.text.clone()).expect("a state that parsed is not empty")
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
