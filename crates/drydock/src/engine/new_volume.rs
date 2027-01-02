//! The volume a new server is given with `--storage`: which one it is, the refusals that come
//! before the first apply, its rows before and after the server's, and their run. The volume is
//! made, or read at Vultr, first, so that a refusal leaves nothing made but the volume; it is
//! attached after the install, once the server's state holds the machine's id; the server's own
//! apply then mounts it. A run that ends after the install is run again with the same command:
//! the volume the server's machine holds is then not asked for again, and only mounted.

use std::collections::BTreeMap;

use drydock_core::error::{Error, Result};
use drydock_core::types::{ServerName, VendorWord, VolumeKind, VolumeName};

use super::event::{Ending, Event};
use super::plan::{Account, Step, StorageChoice, Verb};
use super::server_volume::{ServerVolume, attach_rows};
use super::volume::VolumeAction;
use super::{Action, Engine, Prepared};
use crate::model::VolumeFile;
use crate::tofu::volume::kind_word;
use crate::workdir::Lock;

/// The volume a new server is to hold.
pub(super) struct Chosen {
    server: ServerName,
    name: VolumeName,
    how: How,
}

enum How {
    // The volume does not exist yet: it is made before the server.
    // `region` is the server's, when it is not the default.
    Make {
        size_gb: u32,
        kind: VolumeKind,
        region: Option<VendorWord>,
    },
    // A free volume 1Password holds. Its record may have gone stale, so only Vultr's answer
    // decides: the volume is read before the server is made.
    Read {
        size_gb: u32,
    },
}

/// Settles which volume `action` asks for and refuses what cannot work, from what the store
/// holds and before anything is changed. `held` is the volume the server's machine already has:
/// that one is the answer when it is asked for, and any other is refused (one volume per server).
pub(super) fn chosen_volume(
    volumes: &BTreeMap<VolumeName, VolumeFile>,
    held: Option<&ServerVolume>,
    action: &Action,
    default_region: &VendorWord,
    region: &VendorWord,
) -> Result<Option<Chosen>> {
    let Action::New {
        name: server,
        storage: Some(choice),
        ..
    } = action
    else {
        return Ok(None);
    };
    let (name, asked) = match choice {
        StorageChoice::New { size_gb, kind } => {
            let name = VolumeName::try_from(format!("{server}-data")).map_err(|_| {
                Error::failure(format!(
                    "a volume made with {server} would be named {server}-data, which is not a volume name: make one with storage new, then give its name to --storage"
                ))
            })?;
            (name, Some((*size_gb, *kind)))
        }
        StorageChoice::Existing(name) => (name.clone(), None),
    };
    if let Some(held) = held.filter(|v| !v.gone) {
        if held.name == name {
            return Ok(None);
        }
        return Err(Error::failure(format!(
            "{server} holds volume {}: a server holds one volume",
            held.name
        )));
    }
    let Some(record) = volumes.get(&name) else {
        let Some((size_gb, kind)) = asked else {
            return Err(Error::failure(format!(
                "1Password holds no volume named {name}: storage list shows the volumes, and --storage <GB> makes one"
            )));
        };
        // It is made where the server is: a volume attaches only to a server of its region.
        let region = Some(region.clone()).filter(|region| region != default_region);
        return Ok(Some(Chosen {
            server: server.clone(),
            name,
            how: How::Make {
                size_gb,
                kind,
                region,
            },
        }));
    };
    if record.region != *region {
        return Err(Error::failure(format!(
            "volume {name} is in {} and {server} would be in {region}: a volume attaches only to a server of its own region",
            record.region
        )));
    }
    if let Some((size_gb, kind)) = asked.filter(|asked| *asked != (record.size_gb, record.kind)) {
        return Err(Error::failure(format!(
            "volume {name} exists with {} GB, {}, not {size_gb} GB, {}: give --storage its name to use it, or remove it with storage destroy",
            record.size_gb,
            kind_word(record.kind),
            kind_word(kind)
        )));
    }
    Ok(Some(Chosen {
        server: server.clone(),
        name,
        how: How::Read {
            size_gb: record.size_gb,
        },
    }))
}

impl Engine<'_> {
    /// The rows before every other row (the volume made or read) and the rows after the install
    /// (the attach, its record and the mount).
    pub(super) fn chosen_rows(&self, lock: &Lock, p: &Prepared) -> Result<(Vec<Step>, Vec<Step>)> {
        let Some(chosen) = &p.chosen else {
            return Ok((Vec::new(), Vec::new()));
        };
        let before = self.volume_plan_under(lock, &chosen.first_action())?.steps;
        // The leftover row of a volume would stand first in the server's plan, where it is taken
        // for the server's own, so it is stored by the command that made it, and this is run again.
        if before.first().is_some_and(Step::is_left_behind) {
            return Err(Error::failure(chosen.left_behind()));
        }
        let mut after = attach_rows(&chosen.name, &chosen.server).to_vec();
        after.push(Step::mount(&chosen.name));
        Ok((before, after))
    }

    /// Runs the volume's rows that start at `first`, up to the first that ends in 1Password, as
    /// `volume_group` does for a destroy's.
    pub(super) fn chosen_group(
        &self,
        lock: &Lock,
        chosen: &Chosen,
        rows: &[Step],
        first: usize,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> (Ending, usize) {
        let n = rows
            .iter()
            .position(|s| s.account == Account::OnePassword)
            .map_or(rows.len(), |last| last + 1);
        let own = match rows[0].verb {
            Verb::Create | Verb::Wait => chosen.first_action(),
            _ => VolumeAction::Attach {
                name: chosen.name.clone(),
                server: chosen.server.clone(),
            },
        };
        let (ending, lost) = match self.volume_steps(lock, &own, &rows[..n], first, emit, stop) {
            Ok(ran) => ran,
            Err(e) => {
                emit(Event::StepStarted { step: first });
                emit(Event::StepFailed {
                    step: first,
                    message: e.message,
                });
                (Ending::Failed, false)
            }
        };
        // The wait ended without a record for a volume Vultr no longer lists: there is nothing
        // to attach, so the run ends before the server is made.
        if lost {
            emit(Event::StepStarted { step: first + n });
            emit(Event::StepFailed {
                step: first + n,
                message: format!(
                    "Vultr no longer has volume {}: its item in 1Password is stale",
                    chosen.name
                ),
            });
            return (Ending::Failed, n);
        }
        (ending, n)
    }
}

impl Chosen {
    // The action of the volume rows before the server's: the volume made, or read at Vultr.
    fn first_action(&self) -> VolumeAction {
        let name = self.name.clone();
        match &self.how {
            How::Make {
                size_gb,
                kind,
                region,
            } => VolumeAction::New {
                name,
                size_gb: *size_gb,
                kind: *kind,
                region: region.clone(),
            },
            How::Read { .. } => VolumeAction::Free { name },
        }
    }

    pub(super) fn is(&self, volume: &VolumeName) -> bool {
        self.name == *volume
    }

    // A killed run left the volume's state in its folder: any action on the volume stores it.
    fn left_behind(&self) -> String {
        let name = &self.name;
        let store = match &self.how {
            How::Make {
                size_gb,
                kind,
                region,
            } => {
                let standard = if *kind == VolumeKind::Standard {
                    " --standard"
                } else {
                    ""
                };
                let region = region
                    .as_ref()
                    .map(|region| format!(" --region {region}"))
                    .unwrap_or_default();
                format!("storage new {name} {size_gb}{standard}{region}")
            }
            How::Read { size_gb } => format!("storage grow {name} {size_gb}"),
        };
        format!(
            "a folder holds a state of volume {name} that a killed run left: run {store} to store it, then run this again"
        )
    }

    /// What a run that ends after the install and before the mount tells.
    pub(super) fn unfinished(&self) -> String {
        format!(
            "{} is installed and volume {} is not mounted on it: run the same command again to finish it",
            self.server, self.name
        )
    }
}
