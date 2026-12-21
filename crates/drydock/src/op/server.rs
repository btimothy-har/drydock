//! What 1Password holds for one server: its vault name and each app's login key item. The names
//! are fixed here, so every piece that reads or deletes these objects finds them by the same
//! words.

use std::collections::BTreeSet;

use drydock_core::error::{Error, Result};
use drydock_core::types::{AppName, ItemTitle, ServerName, VaultName};
use serde_json::Value;

use super::OpClient;
use super::items::is_tagged;

pub fn vault_name(server: &ServerName) -> VaultName {
    VaultName::try_from(format!("srv-{server}")).expect("a prefixed name is plain text")
}

// What the title of every login key item of a server starts with.
fn login_key_prefix(server: &ServerName) -> String {
    format!("login key {server} ")
}

/// The item that holds the private half of an app's login key, in the vault.
pub fn login_key_title(server: &ServerName, app: &AppName) -> ItemTitle {
    ItemTitle::try_from(format!("{}{app}", login_key_prefix(server)))
        .expect("a prefixed name is plain text")
}

impl OpClient {
    /// Deletes the app's login key by the id of the item drydock tagged and titled for it. An
    /// item of that title the owner made (untagged) is never touched, and never counted.
    pub fn delete_login_key(&self, server: &ServerName, app: &AppName) -> Result<()> {
        let title = login_key_title(server, app);
        let keys: Vec<Value> = self
            .list_own_items()?
            .into_iter()
            .filter(|listed| is_tagged(listed) && listed["title"] == title.as_str())
            .collect();
        match keys.as_slice() {
            [] => Ok(()),
            [key] => {
                let id = key["id"]
                    .as_str()
                    .ok_or_else(|| Error::failure("op item list printed an item without an id"))?;
                self.remove_own_item(id)
            }
            _ => Err(Error::failure(format!(
                "vault {} holds two items titled \"{title}\": delete one in 1Password, then run this again",
                self.vault()
            ))),
        }
    }

    /// The apps whose login key item drydock made for the server, by one list of the vault: the
    /// items tagged as drydock's whose title is `login key <server> <app>` for a valid app name.
    /// An item the owner made, another server's key and a title that only starts like one are
    /// not among them.
    pub fn login_keys_of(&self, server: &ServerName) -> Result<BTreeSet<AppName>> {
        let prefix = login_key_prefix(server);
        Ok(self
            .list_own_items()?
            .iter()
            .filter(|listed| is_tagged(listed))
            .filter_map(|listed| listed["title"].as_str()?.strip_prefix(&prefix))
            .filter_map(|app| AppName::try_from(app.to_owned()).ok())
            .collect())
    }
}
