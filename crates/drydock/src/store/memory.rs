//! The store of the tests: everything in memory, behaving as the 1Password store does at the
//! `Store` interface. The engine's rigs run on it; the op stand-in tests only the other store.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use drydock_core::error::{Error, Result};
use drydock_core::types::ServerName;

use super::{
    FIRST_WRITE_NEEDS_A_STATE, LOAD_BEFORE_WRITING, SETTINGS_BEFORE_SERVERS, ServerRow, Snapshot,
    StateFile, Store, Want, Write, refuse_stale,
};
use crate::model::{ServerFile, Settings};

#[derive(Default)]
pub struct MemoryStore {
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    loaded: bool,
    settings: Option<Settings>,
    servers: BTreeMap<ServerName, Row>,
}

struct Row {
    record: ServerFile,
    state: StateFile,
    version: u32,
}

impl MemoryStore {
    pub fn new() -> MemoryStore {
        MemoryStore::default()
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Store for MemoryStore {
    fn load(&self, want: &Want) -> Result<Snapshot> {
        let mut held = self.held();
        held.loaded = true;
        let servers = held
            .servers
            .iter()
            .map(|(name, row)| {
                let row = ServerRow {
                    record: row.record.clone(),
                    state_serial: row.state.serial(),
                    state_lineage: row.state.lineage().to_owned(),
                    version: row.version,
                    state: want.states.contains(name).then(|| row.state.clone()),
                    attached_serial: None,
                };
                (name.clone(), row)
            })
            .collect();
        Ok(Snapshot {
            settings: held.settings.clone(),
            servers,
        })
    }

    fn write(&self, write: Write) -> Result<()> {
        let mut held = self.held();
        if !held.loaded {
            return Err(Error::failure(LOAD_BEFORE_WRITING));
        }
        let settings_saved = held.settings.is_some();
        match (held.servers.get_mut(&write.server), write.state) {
            (Some(row), state) => {
                if let Some(state) = &state {
                    refuse_stale(
                        &write.server,
                        (row.state.serial(), row.state.lineage()),
                        state,
                    )?;
                }
                row.record = write.record;
                if let Some(state) = state {
                    row.state = state;
                }
                row.version += 1;
            }
            (None, Some(_)) if !settings_saved => {
                return Err(Error::failure(SETTINGS_BEFORE_SERVERS));
            }
            (None, Some(state)) => {
                held.servers.insert(
                    write.server,
                    Row {
                        record: write.record,
                        state,
                        version: 1,
                    },
                );
            }
            (None, None) => return Err(Error::failure(FIRST_WRITE_NEEDS_A_STATE)),
        }
        Ok(())
    }

    fn save_settings(&self, settings: &Settings) -> Result<()> {
        let mut held = self.held();
        if !held.loaded {
            return Err(Error::failure(LOAD_BEFORE_WRITING));
        }
        held.settings = Some(settings.clone());
        Ok(())
    }

    fn forget(&self, server: &ServerName) -> Result<()> {
        let mut held = self.held();
        if !held.loaded {
            return Err(Error::failure(LOAD_BEFORE_WRITING));
        }
        held.servers.remove(server);
        Ok(())
    }
}
