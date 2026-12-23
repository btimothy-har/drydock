//! Where drydock keeps what it knows between runs: the settings, one row per server and one per
//! volume.
//! The engine reads and writes only through `Store`; the 1Password store and the in-memory one
//! are its two implementations.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use drydock_core::error::{Error, Result};
use drydock_core::process::Secret;
use drydock_core::types::{MacName, ServerName, VolumeName};
use serde::Deserialize;

use crate::model::{MacFile, Personal, ServerFile, Settings, VolumeFile};

mod memory;
mod one_password;

pub use memory::MemoryStore;
pub use one_password::OnePasswordStore;

/// What both stores say to the write of a server that has no row yet and carries no state.
const FIRST_WRITE_NEEDS_A_STATE: &str = "the first write of a server carries its state";

/// The same for a volume.
const FIRST_VOLUME_WRITE_NEEDS_A_STATE: &str = "the first write of a volume carries its state";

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
fn refuse_stale(what: &impl fmt::Display, held: (u64, &str), state: &StateFile) -> Result<()> {
    if state.lineage() != held.1 {
        Err(Error::failure(format!(
            "the state to write for {what} is of another lineage than the one the store holds for it: it is not stored"
        )))
    } else if state.serial() < held.0 {
        Err(Error::failure(format!(
            "the state to write for {what} is older than the one the store holds for it (serial {} against {}): it is not stored",
            state.serial(),
            held.0
        )))
    } else {
        Ok(())
    }
}

/// The rule both stores apply to a volume's state before they store it: it holds the volume.
fn refuse_without_the_volume(volume: &VolumeName, state: &StateFile) -> Result<()> {
    if state.holds_the_volume() {
        Ok(())
    } else {
        Err(Error::failure(format!(
            "the state to write for volume {volume} does not hold the volume: it is not stored"
        )))
    }
}

pub trait Store {
    /// Everything the store holds: the settings and every server's and volume's row. The state
    /// file of a row is fetched only for the servers and volumes in `want`.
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

    /// `write` for a volume's row. The state of a volume must hold the volume: one that does not
    /// (Vultr no longer lists it) is refused, so no later apply starts from it and makes an
    /// empty one.
    fn write_volume(&self, write: VolumeWrite) -> Result<()>;

    /// `forget` for a volume's row.
    fn forget_volume(&self, volume: &VolumeName) -> Result<()>;

    /// Makes the empty item `personal` when the store holds none, for the person to fill in.
    /// Like `write`, only after a load.
    fn make_personal(&self) -> Result<()>;

    /// Makes the item `mac <name>` hold `record`, made when the store holds none. Like `write`,
    /// only after a load.
    fn write_mac(&self, name: &MacName, record: &MacFile) -> Result<()>;
}

/// The servers and volumes whose state file `load` fetches. The engine wants the state of the
/// server or volume an action plans or runs.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Want {
    pub states: BTreeSet<ServerName>,
    pub volume_states: BTreeSet<VolumeName>,
    /// The Mac whose toolchain is read: only the item `personal` and the item of that Mac, no
    /// server's and no other Mac's. Without it no Mac's item is read.
    pub mac: Option<MacName>,
}

#[derive(Debug)]
pub struct Snapshot {
    /// `None` before the first start.
    pub settings: Option<Settings>,
    pub servers: BTreeMap<ServerName, ServerRow>,
    pub volumes: BTreeMap<VolumeName, VolumeRow>,
    /// The item `personal`; `None` when the store holds none.
    pub personal: Option<Personal>,
    /// The item of the Mac `Want::mac` names; `None` when the store holds none.
    pub mac: Option<MacFile>,
}

pub type ServerRow = Row<ServerFile>;
pub type VolumeRow = Row<VolumeFile>;

/// What the store holds of a server or of a volume: its record, and the marks of its state.
#[derive(Debug)]
pub struct Row<R> {
    pub record: R,
    pub state_serial: u64,
    pub state_lineage: String,
    /// How many times the row was written; 1Password counts one per call.
    pub version: u32,
    /// Only for a row in `Want`, and `None` for one whose stored state is not the
    /// one its marks say (a partial edit by hand): the row's record and marks are still read.
    pub state: Option<StateFile>,
    /// The serial of an attachment of the row's lineage that is not the state its marks say (a
    /// hand edit, or a write cut between the attachment and the marks); only for a row in
    /// `Want`. A repair must not put an older state over it.
    pub attached_serial: Option<u64>,
}

#[derive(Debug)]
pub struct Write {
    pub server: ServerName,
    pub record: ServerFile,
    /// `None` leaves the state the row holds as it is.
    pub state: Option<StateFile>,
}

#[derive(Debug)]
pub struct VolumeWrite {
    pub volume: VolumeName,
    pub record: VolumeFile,
    /// `None` leaves the state the row holds as it is.
    pub state: Option<StateFile>,
}

/// OpenTofu's plain state of one server or volume: the text exactly as OpenTofu wrote it, and the
/// `serial` and `lineage` read from it, which tell two states of one stack apart. It holds
/// keys, so nothing prints it.
#[derive(Clone)]
pub struct StateFile {
    text: String,
    serial: u64,
    lineage: String,
    machine: bool,
    volume: bool,
    empty: bool,
    outputs: BTreeMap<&'static str, String>,
}

// The type of the resource that is the machine; the others (the tailnet key) are made before it.
const MACHINE_TYPE: &str = "vultr_instance";

// The type of the resource that is a volume.
const VOLUME_TYPE: &str = "vultr_block_storage";

// The outputs of a state that `output` gives: a volume's, and a server's instance. The others are
// not kept, one of a server's being the token that runs its tunnel.
const OUTPUTS: [&str; 7] = [
    "id",
    "mount_id",
    "attached_to",
    "size_gb",
    "region",
    "kind",
    "instance_id",
];

impl StateFile {
    /// The error says nothing of what the bytes hold.
    pub fn parse(bytes: Vec<u8>) -> Result<StateFile> {
        #[derive(Deserialize)]
        struct Marks {
            serial: u64,
            lineage: String,
            #[serde(default)]
            resources: Vec<Resource>,
            #[serde(default)]
            outputs: BTreeMap<String, Output>,
        }
        #[derive(Deserialize)]
        struct Output {
            #[serde(default)]
            value: serde_json::Value,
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
        let holds = |kind: &str| {
            marks.resources.iter().any(|r| {
                r.mode.as_deref() == Some("managed") && r.kind == kind && !r.instances.is_empty()
            })
        };
        let outputs = OUTPUTS
            .into_iter()
            .filter_map(|name| {
                let value = match &marks.outputs.get(name)?.value {
                    serde_json::Value::String(text) => text.clone(),
                    serde_json::Value::Number(number) => number.to_string(),
                    _ => return None,
                };
                (!value.is_empty()).then_some((name, value))
            })
            .collect();
        Ok(StateFile {
            machine: holds(MACHINE_TYPE),
            volume: holds(VOLUME_TYPE),
            empty: marks.resources.is_empty(),
            outputs,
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

    /// Whether the state holds the machine: it names an instance, not only the key it joins by.
    pub fn holds_the_machine(&self) -> bool {
        self.machine
    }

    /// Whether the state holds a volume: Vultr listed it at the last refresh.
    pub fn holds_the_volume(&self) -> bool {
        self.volume
    }

    /// The output `name` of the state, a string or a number: `id`, `mount_id`, `attached_to`,
    /// `size_gb`, `region` and `kind` of a volume, `instance_id` of a server. None when the state
    /// has no such output or it is empty (a volume that is attached to nothing has an empty
    /// `attached_to`); no other output is read.
    pub fn output(&self, name: &str) -> Option<&str> {
        self.outputs.get(name).map(String::as_str)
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
