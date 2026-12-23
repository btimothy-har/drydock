//! The store of the tests: everything in memory, behaving as the 1Password store does at the
//! `Store` interface. The engine's rigs run on it; the op stand-in tests only the other store.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use drydock_core::error::{Error, Result};
use drydock_core::types::{MacName, ServerName, VolumeName};

use super::{
    FIRST_VOLUME_WRITE_NEEDS_A_STATE, FIRST_WRITE_NEEDS_A_STATE, LOAD_BEFORE_WRITING,
    SETTINGS_BEFORE_SERVERS, ServerRow, Snapshot, StateFile, Store, VolumeRow, VolumeWrite, Want,
    Write, refuse_stale, refuse_without_the_volume,
};
use crate::model::{MacFile, Personal, ServerFile, Settings, VolumeFile};

#[derive(Default)]
pub struct MemoryStore {
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    loaded: bool,
    settings: Option<Settings>,
    servers: BTreeMap<ServerName, Row<ServerFile>>,
    volumes: BTreeMap<VolumeName, Row<VolumeFile>>,
    personal: Option<Personal>,
    macs: BTreeMap<MacName, MacFile>,
}

struct Row<R> {
    record: R,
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
        let volumes = held
            .volumes
            .iter()
            .map(|(name, row)| {
                let row = VolumeRow {
                    record: row.record.clone(),
                    state_serial: row.state.serial(),
                    state_lineage: row.state.lineage().to_owned(),
                    version: row.version,
                    state: want.volume_states.contains(name).then(|| row.state.clone()),
                    attached_serial: None,
                };
                (name.clone(), row)
            })
            .collect();
        Ok(Snapshot {
            settings: held.settings.clone(),
            servers,
            volumes,
            personal: held.personal.clone(),
            mac: want
                .mac
                .as_ref()
                .and_then(|name| held.macs.get(name).cloned()),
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
                        &format_args!("server {}", write.server),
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

    fn write_volume(&self, write: VolumeWrite) -> Result<()> {
        let mut held = self.held();
        if !held.loaded {
            return Err(Error::failure(LOAD_BEFORE_WRITING));
        }
        if let Some(state) = &write.state {
            refuse_without_the_volume(&write.volume, state)?;
        }
        match (held.volumes.get_mut(&write.volume), write.state) {
            (Some(row), state) => {
                if let Some(state) = &state {
                    refuse_stale(
                        &format_args!("volume {}", write.volume),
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
            (None, Some(state)) => {
                held.volumes.insert(
                    write.volume,
                    Row {
                        record: write.record,
                        state,
                        version: 1,
                    },
                );
            }
            (None, None) => return Err(Error::failure(FIRST_VOLUME_WRITE_NEEDS_A_STATE)),
        }
        Ok(())
    }

    fn forget_volume(&self, volume: &VolumeName) -> Result<()> {
        let mut held = self.held();
        if !held.loaded {
            return Err(Error::failure(LOAD_BEFORE_WRITING));
        }
        held.volumes.remove(volume);
        Ok(())
    }

    fn make_personal(&self) -> Result<()> {
        let mut held = self.held();
        if !held.loaded {
            return Err(Error::failure(LOAD_BEFORE_WRITING));
        }
        held.personal.get_or_insert_with(Personal::default);
        Ok(())
    }

    fn write_mac(&self, name: &MacName, record: &MacFile) -> Result<()> {
        let mut held = self.held();
        if !held.loaded {
            return Err(Error::failure(LOAD_BEFORE_WRITING));
        }
        held.macs.insert(name.clone(), record.clone());
        Ok(())
    }
}
