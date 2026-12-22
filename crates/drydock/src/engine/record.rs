use std::collections::BTreeMap;
use std::fmt::Display;

use drydock_core::error::{Error, Result};
use drydock_core::types::{Package, Profile, VendorWord};

use super::Action;
use super::toolchain::{applied, kept_profiles, unique, words};
use crate::model::{ServerFile, Settings};
use crate::store::Row;
use crate::workdir::{ASIDE, Dir};

// What a killed run left in the server's folder: a state newer than the one the store holds.
// `repairs` is set when the store's own copy of its state did not match what its row says, so the
// state in the folder is stored in its place.
pub(super) struct Left {
    pub(super) repairs: bool,
}

// The record of the server the action makes: the known one (the folder's when a leftover is
// stored first, else the row's), which what a person gave may not change, or a new one made of
// what they gave and the settings' defaults. A destroy's is the known one.
pub(super) fn record_of(
    known: Option<&ServerFile>,
    settings: &Settings,
    action: &Action,
) -> Result<ServerFile> {
    let (name, region, size, profiles, packages) = match action {
        Action::New {
            name,
            region,
            size,
            profiles,
            packages,
            ..
        } => (name, region, size, profiles, packages),
        Action::Destroy { name, .. } => {
            return known
                .cloned()
                .ok_or_else(|| Error::failure(format!("1Password holds no server named {name}")));
        }
        Action::AddApp { server, .. }
        | Action::RemoveApp { server, .. }
        | Action::Toolchain { server, .. } => {
            let mut record = known
                .filter(|record| record.host_key.is_some())
                .cloned()
                .ok_or_else(|| {
                    Error::failure(format!(
                        "{server} has no entry with a recorded host key: run drydock server new {server} first"
                    ))
                })?;
            if let Action::Toolchain {
                profiles, packages, ..
            } = action
            {
                given_lists(&mut record, profiles.as_deref(), packages.as_deref());
            }
            return Ok(record);
        }
    };
    let Some(known) = known else {
        return Ok(ServerFile {
            region: region
                .clone()
                .unwrap_or_else(|| settings.defaults.region.clone()),
            size: size
                .clone()
                .unwrap_or_else(|| settings.defaults.size.clone()),
            image: settings.vultr.os.clone(),
            secret_service_account: None,
            host_key: None,
            device_id: None,
            volume: None,
            profiles: profiles.as_deref().map(kept_profiles).unwrap_or_default(),
            packages: packages.as_deref().map(unique).unwrap_or_default(),
            apps: BTreeMap::new(),
        });
    };
    let differs = |given: &Option<VendorWord>, current: &VendorWord| {
        given.as_ref().is_some_and(|given| given != current)
    };
    if differs(region, &known.region) || differs(size, &known.size) {
        return Err(Error::failure(format!(
            "{name} is already made in region {}, size {}; its region and size cannot be changed",
            known.region, known.size
        )));
    }
    // A server whose login never recorded its host key has had no switch: it takes the lists
    // this new gives.
    if known.host_key.is_none() {
        let mut record = known.clone();
        given_lists(&mut record, profiles.as_deref(), packages.as_deref());
        return Ok(record);
    }
    // The toolchain of a made server is changed by `drydock toolchain`, never by a new.
    let made_with = |kind: &str, list: String| {
        Err(Error::failure(format!(
            "{name} is already made with {kind} {list}: change them with drydock toolchain {name}"
        )))
    };
    if profiles
        .as_deref()
        .is_some_and(|given| kept_profiles(given) != kept_profiles(&known.profiles))
    {
        let list = applied(known);
        return made_with("profiles", words(list.iter().map(|p| p.as_str())));
    }
    if packages
        .as_deref()
        .is_some_and(|given| unique(given) != unique(&known.packages))
    {
        let list = words(known.packages.iter().map(|p| p.as_str()));
        return made_with(
            "packages",
            if list.is_empty() {
                "none".to_owned()
            } else {
                list
            },
        );
    }
    Ok(known.clone())
}

// The lists a person gave in place of the record's; one not given keeps the record's.
fn given_lists(
    record: &mut ServerFile,
    profiles: Option<&[Profile]>,
    packages: Option<&[Package]>,
) {
    if let Some(given) = profiles {
        record.profiles = kept_profiles(given);
    }
    if let Some(given) = packages {
        record.packages = unique(given);
    }
}

// A file of the server's or volume's folder that cannot be read: the folder is named and the way
// on told.
pub(super) fn unreadable<N, R>(dir: &Dir<N, R>, e: Error) -> Error {
    Error::failure(format!(
        "{}: {}; {ASIDE}",
        dir.folder().display(),
        e.message
    ))
}

// Reads the state in the server's or volume's folder and the one in the store's row, both before
// anything is touched, and settles which is the newer: none is left, or the folder's is a leftover
// of a killed run that the first step stores. A stale state in the folder is replaced by the
// row's, and the row's is put in an empty folder for OpenTofu to read. With no row, a folder state
// that lists no resources is what a destroy ended when it was killed between the store's forget
// and the folder's end: there is nothing in it to store, and it is emptied.
pub(super) fn settle<N: Display, R>(
    dir: &Dir<N, R>,
    name: &N,
    row: Option<&Row<R>>,
) -> Result<Option<Left>> {
    let folder = dir.folder().display();
    let found = dir.state().map_err(|e| unreadable(dir, e))?;
    let unmatched = || {
        Error::failure(format!(
            "the state in 1Password's item for {name} is not the one its marks say, and {folder} has none newer to store in its place: restore an earlier version of the item in 1Password, then run this again"
        ))
    };
    let Some(row) = row else {
        return match found {
            Some(state) if state.holds_no_resources() => dir.remove_state().map(|()| None),
            Some(_) => Ok(Some(Left { repairs: false })),
            None => Ok(None),
        };
    };
    let Some(found) = found else {
        let state = row.state.as_ref().ok_or_else(unmatched)?;
        dir.put_state(state)?;
        return Ok(None);
    };
    if found.lineage() != row.state_lineage {
        return Err(Error::failure(format!(
            "{folder} holds a state of another lineage than the one 1Password holds for {name}: {ASIDE}"
        )));
    }
    let left = |repairs| Ok(Some(Left { repairs }));
    let Some(held) = &row.state else {
        if let Some(attached) = row.attached_serial.filter(|a| *a > found.serial()) {
            return Err(Error::failure(format!(
                "the state attached to 1Password's item for {name} has serial {attached}, newer than the serial {} in {folder}, though the item's marks say {}: drydock does not replace it; set the item's state serial to {attached} to keep that state, or restore an earlier version of the item, then run this again",
                found.serial(),
                row.state_serial
            )));
        }
        return if found.serial() >= row.state_serial {
            left(true)
        } else {
            Err(unmatched())
        };
    };
    match found.serial().cmp(&row.state_serial) {
        std::cmp::Ordering::Greater => left(false),
        std::cmp::Ordering::Equal if found.bytes() == held.bytes() => Ok(None),
        std::cmp::Ordering::Equal => Err(Error::failure(format!(
            "{folder} and 1Password hold two different states of {name} with the same serial: drydock does not choose between them; {ASIDE}"
        ))),
        std::cmp::Ordering::Less => {
            dir.put_state(held)?;
            Ok(None)
        }
    }
}
