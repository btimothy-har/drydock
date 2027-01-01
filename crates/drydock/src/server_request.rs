//! The request the server is told to apply, built from a server's entry in the files alone, so
//! every action that calls the server sends the same one.
//!
//! The server takes a request as the whole truth: an app missing from it is retired, an app
//! without its Environment loses its secrets, and a `private` name that differs is an update.
//! So every request lists every app that has a login key, with its port, its private name, its services
//! and its Environment; an action that changes the entry (an app added or removed, names saved) passes
//! the entry as it will be after the change.
//!
//! A token is not an argument: the caller that has a public app's tunnel run token, or the token of
//! an app's Environment, sets it on the returned request. The server's volume is: `on_machine` says
//! which one is its `/data`, and every request to the server carries it.

use drydock_core::error::{Error, Result};
use drydock_core::request::{Request, RequestApp, RequestService, RequestStorage, WireVersion};
use drydock_core::types::{NonEmpty, VolumeName};

use crate::model::{SeenVolume, ServerFile, VolumeFile};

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
                services: (app.services.iter())
                    .map(|(label, service)| {
                        let service = RequestService {
                            port: service.port,
                            private: service.private.clone(),
                        };
                        (label.clone(), service)
                    })
                    .collect(),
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

/// The volumes on a server's machine, as their records say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnMachine {
    /// The one that is the server's `/data`, which every request to it carries.
    pub data: RequestStorage,
    /// A second one: a move of `/data` began, or somebody attached it at Vultr.
    pub beside: Option<RequestStorage>,
}

/// The volumes attached to the server whose own instance is `instance` (its `instance_id` in its
/// state): those whose items name that instance. Decided on the id and never on the name, so a
/// new server with a destroyed one's name is not sent its volume. Of two, `seen`, the volume the
/// server's record names, is the one at `/data`: a move writes it before the second one is
/// attached, and again once the first one is off.
pub fn on_machine<'v>(
    instance: Option<&str>,
    volumes: impl IntoIterator<Item = (&'v VolumeName, &'v VolumeFile)>,
    seen: Option<&SeenVolume>,
) -> Result<Option<OnMachine>> {
    let on = |i: &Option<NonEmpty>| i.as_ref().map(|i| i.as_str()) == instance;
    let mut found: Vec<RequestStorage> = volumes
        .into_iter()
        .filter(|(_, volume)| instance.is_some() && on(&volume.instance))
        .map(|(name, volume)| RequestStorage {
            volume: name.clone(),
            serial: volume.mount_id.clone(),
        })
        .collect();
    let at = match found.len() {
        0 => return Ok(None),
        1 => 0,
        _ => found
            .iter()
            .position(|s| {
                seen.is_some_and(|seen| {
                    seen.name == s.volume && Some(seen.instance.as_str()) == instance
                })
            })
            .ok_or_else(|| Error::failure(two_volumes(&found[0].volume, &found[1].volume)))?,
    };
    let data = found.remove(at);
    Ok(Some(OnMachine {
        data,
        beside: found.into_iter().next(),
    }))
}

/// The refusal of two volumes on one machine that no move put there.
pub(crate) fn two_volumes(one: &VolumeName, other: &VolumeName) -> String {
    format!(
        "volumes {one} and {other} are both on this server's machine, and 1Password does not say which of them is /data: take the one that is not off in Vultr's console, then run drydock storage grow with its name and its present size, which reads Vultr again"
    )
}
