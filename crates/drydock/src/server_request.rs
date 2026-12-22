//! The request the server is told to apply, built from a server's entry in the files alone, so
//! every action that calls the server sends the same one.
//!
//! The server takes a request as the whole truth: an app missing from it is retired, an app
//! without its item stops fetching its secrets, and a `private` name that differs is an update.
//! So every request lists every app that has a login key, with its port, its private name and
//! its item; an action that changes the entry (an app added or removed, names saved) passes the
//! entry as it will be after the change. A vault or an item the server cannot find does no
//! harm: its fetch fails and says so; what is left out does.
//!
//! A public app's tunnel run token is not an argument: the caller that has one sets
//! `tunnel_token` on the returned request. The server's volume is: `storage_of` says which one
//! the server holds, and every request to the server carries it.

use std::collections::BTreeMap;

use drydock_core::request::{Request, RequestApp, RequestStorage, WireToken, WireVersion};
use drydock_core::types::{ItemTitle, ServerName, VolumeName};

use crate::model::{ServerFile, VolumeFile};
use crate::op::server::vault_name;

/// The vault and the items are named once the entry has a service account; an app has its item
/// when it lists secret names. `vault_token` is the one thing an action brings: the token of a
/// service account made in this run.
pub fn request_of(
    server: &ServerName,
    record: &ServerFile,
    vault_token: Option<WireToken>,
    storage: Option<RequestStorage>,
) -> Request {
    let vaulted = record.secret_service_account.is_some();
    let apps = record
        .apps
        .iter()
        .filter_map(|(name, app)| {
            let login_key = app.login_key.clone()?;
            let secrets_item = (vaulted && !app.secrets.is_empty()).then(|| {
                ItemTitle::try_from(name.as_str().to_owned()).expect("an app name is a title")
            });
            let wanted = RequestApp {
                login_key,
                port: app.port,
                private: app.private.clone(),
                secrets_item,
            };
            Some((name.clone(), wanted))
        })
        .collect();
    Request {
        version: WireVersion::try_from(1).expect("1 is the version"),
        vault: vaulted.then(|| vault_name(server)),
        apps,
        tunnel_token: None,
        vault_token,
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
