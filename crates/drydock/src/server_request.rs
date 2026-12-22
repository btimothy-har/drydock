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
//! `tunnel_token` on the returned request.

use drydock_core::request::{Request, RequestApp, WireToken, WireVersion};
use drydock_core::types::{ItemTitle, ServerName};

use crate::model::ServerFile;
use crate::op::server::vault_name;

/// The vault and the items are named once the entry has a service account; an app has its item
/// when it lists secret names. `vault_token` is the one thing an action brings: the token of a
/// service account made in this run.
pub fn request_of(
    server: &ServerName,
    record: &ServerFile,
    vault_token: Option<WireToken>,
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
        storage: None,
    }
}
