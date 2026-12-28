//! The request the server is told to apply, built from a server's entry in the files alone, so
//! every action that calls the server sends the same one.
//!
//! The server takes a request as the whole truth: an app missing from it is retired, an app
//! without its Environment loses its secrets, and a `private` name that differs is an update.
//! So every request lists every app that has a login key, with its port, its private name and its
//! Environment; an action that changes the entry (an app added or removed, names saved) passes
//! the entry as it will be after the change.
//!
//! A token is not an argument: the caller that has a public app's tunnel run token, or the token
//! of an app's Environment, sets it on the returned request. The server's volume is: `storage_of` says which one
//! the server holds, and every request to the server carries it.

use std::collections::BTreeMap;

use drydock_core::request::{Request, RequestApp, RequestStorage, WireVersion};
use drydock_core::types::VolumeName;

use crate::model::{ServerFile, VolumeFile};

pub fn request_of(record: &ServerFile, storage: Option<RequestStorage>) -> Request {
    let apps = record
        .apps
        .iter()
        .filter_map(|(name, app)| {
            let login_key = app.login_key.clone()?;
            let wanted = RequestApp {
                login_key,
                port: app.port,
                private: app.private.clone(),
                environment: app.environment.clone(),
                environment_token: None,
            };
            Some((name.clone(), wanted))
        })
        .collect();
    Request {
        version: WireVersion::try_from(1).expect("1 is the version"),
        apps,
        tunnel_token: None,
        storage,
    }
}

/// The volume attached to the server whose own instance is `instance` (its `instance_id` in its
/// state): the one whose item names that instance. Decided on the id and never on the name, so a
/// new server with a destroyed one's name is not sent its volume.
pub fn storage_of(
    instance: Option<&str>,
    volumes: &BTreeMap<VolumeName, VolumeFile>,
) -> Option<RequestStorage> {
    let instance = instance?;
    volumes
        .iter()
        .find(|(_, volume)| {
            volume
                .instance
                .as_ref()
                .is_some_and(|i| i.as_str() == instance)
        })
        .map(|(name, volume)| RequestStorage {
            volume: name.clone(),
            serial: volume.mount_id.clone(),
        })
}
