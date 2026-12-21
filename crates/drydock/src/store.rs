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

/// The rule both stores apply to a write that carries a state, given the serial and lineage the
/// row holds: the state must be of the row's lineage and no older than it. It guards against
/// stale recovery material left on this machine, not against a second machine writing between
/// this one's load and write: nothing here compares and sets across machines. The words say
/// nothing of what the states hold.
fn refuse_stale(server: &ServerName, held: (u64, &str), state: &StateFile) -> Result<()> {
    if state.lineage() != held.1 {
        Err(Error::failure(format!(
            "the state to write for {server} is of another lineage than the one the store holds for it: it is not stored"
        )))
    } else if state.serial() < held.0 {
        Err(Error::failure(format!(
            "the state to write for {server} is older than the one the store holds for it (serial {} against {}): it is not stored",
            state.serial(),
            held.0
        )))
    } else {
        Ok(())
    }
}

pub trait Store {
    /// Everything the store holds: the settings and every server's row. The state file of a
    /// server is fetched only for the servers in `want`.
    fn load(&self, want: &Want) -> Result<Snapshot>;

    /// Makes the server's row the one in `write`: its record, and its state when the write
    /// carries one. A row that is not there yet is made, and its first write carries a state.
    /// A state is refused when it has another lineage than the row's, or the row's lineage and a
    /// lower serial; an equal serial is a retry and is accepted. The 1Password store reads the
    /// state back and fails when it holds another than the one written. A store is loaded before
    /// it is written: what it knows of the rows comes from the load.
    fn write(&self, write: Write) -> Result<()>;

    /// Makes `settings` the settings the store holds, the first start's write included. Like
    /// `write`, only after a load.
    fn save_settings(&self, settings: &Settings) -> Result<()>;

    /// Removes the server's row, its state with it. A row that is not there is not an error.
    /// Like `write`, only after a load, and only a row the store itself loaded or wrote: an item
    /// of the same title that the load did not see as drydock's own is left alone.
    fn forget(&self, server: &ServerName) -> Result<()>;
}

/// The servers whose state file `load` fetches. The engine wants the state of the server an
/// action plans or runs.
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
    /// Only for a server in `Want::states`, and `None` for one whose stored state is not the
    /// one its marks say (a partial edit by hand): the row's record and marks are still read.
    pub state: Option<StateFile>,
    /// The serial of an attachment of the row's lineage that is not the state its marks say (a
    /// hand edit, or a write cut between the attachment and the marks); only for a server in
    /// `Want::states`. A repair must not put an older state over it.
    pub attached_serial: Option<u64>,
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
    machine: bool,
    empty: bool,
}

// The type of the resource that is the machine; the others (the tailnet key) are made before it.
const MACHINE_TYPE: &str = "vultr_instance";

impl StateFile {
    /// The error says nothing of what the bytes hold.
    pub fn parse(bytes: Vec<u8>) -> Result<StateFile> {
        #[derive(Deserialize)]
        struct Marks {
            serial: u64,
            lineage: String,
            #[serde(default)]
            resources: Vec<Resource>,
        }
        #[derive(Deserialize)]
        struct Resource {
            mode: Option<String>,
            #[serde(rename = "type")]
            kind: String,
            #[serde(default)]
            instances: Vec<serde::de::IgnoredAny>,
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
            machine: marks.resources.iter().any(|r| {
                r.mode.as_deref() == Some("managed")
                    && r.kind == MACHINE_TYPE
                    && !r.instances.is_empty()
            }),
            empty: marks.resources.is_empty(),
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

    /// Whether the state holds the machine: it names an instance, not only the key it joins by.
    pub fn holds_the_machine(&self) -> bool {
        self.machine
    }

    /// Whether the state lists no resources, as the state a destroy ended.
    pub fn holds_no_resources(&self) -> bool {
        self.empty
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
