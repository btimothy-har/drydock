//! What 1Password holds for one server's secrets: its vault, its read-only service account, the
//! token item in vault `drydock` and each app's item. The names are fixed here, so every piece
//! that reads or deletes these objects finds them by the same words.

use drydock_core::error::{Error, Result};
use drydock_core::process::Secret;
use drydock_core::types::{AppName, ItemTitle, SecretName, ServerName, VaultName};

use super::{
    Field, OPERATOR_ITEM, OPERATOR_VAULT, OpClient, OpMode, not_there, succeeded, titles_of,
};

const TOKEN_FIELD: &str = "token";

pub fn vault_name(server: &ServerName) -> VaultName {
    VaultName::try_from(format!("srv-{server}")).expect("a prefixed name is plain text")
}

pub fn token_title(server: &ServerName) -> ItemTitle {
    ItemTitle::try_from(format!("srv-{server} token")).expect("a prefixed name is plain text")
}

/// The item that holds the private half of an app's login key, in vault `drydock`.
pub fn login_key_title(server: &ServerName, app: &AppName) -> ItemTitle {
    ItemTitle::try_from(format!("login key {server} {app}")).expect("a prefixed name is plain text")
}

pub fn account_name(server: &ServerName, n: u32) -> String {
    format!("srv-{server}-{n}")
}

/// The name of the account to make: the first, or the one after `held`, the account the files
/// name. A number is never used twice, so an account whose token was lost is never mistaken
/// for the new one.
pub fn next_account(server: &ServerName, held: Option<&str>) -> Result<String> {
    let Some(held) = held else {
        return Ok(account_name(server, 1));
    };
    // Only the numbers drydock writes: no sign, no leading zero, and one to add to.
    let next = held
        .strip_prefix(&format!("srv-{server}-"))
        .filter(|n| !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|n| n.parse::<u32>().ok())
        .and_then(|n| n.checked_add(1));
    match next {
        Some(n) => Ok(account_name(server, n)),
        None => Err(Error::failure(format!(
            "the recorded service account \"{held}\" is not named srv-{server}-<number>"
        ))),
    }
}

/// What 1Password holds, by titles: no value is ever read to make it.
#[derive(Debug, PartialEq, Eq)]
pub struct Standing {
    pub vault: bool,
    pub token_item: bool,
    /// The titles in the server's vault.
    pub items: Vec<String>,
    /// The apps among those `holdings` was asked about whose login key item is in vault `drydock`;
    /// `standing` asks about none.
    pub login_keys: Vec<AppName>,
}

fn cannot_read(server: &ServerName) -> Error {
    Error::failure(format!(
        "DRYDOCK_OP_MODE=writes cannot tell what 1Password holds for {server}: run without it"
    ))
}

impl OpClient {
    /// `held` is the service account the files name for the server. With none, a vault of the
    /// server's name is an earlier server's and stops the run. With one, the vault and the token
    /// item are listed: a token item missing means the token was lost, and the caller names
    /// the account for deletion.
    pub fn standing(&self, server: &ServerName, held: Option<&str>) -> Result<Standing> {
        let vault = vault_name(server);
        let Some(account) = held else {
            if self.vault_exists(vault.as_str())? {
                return Err(Error::failure(format!(
                    "1Password already has a vault named {vault} and the files record no service account for it: a vault of an earlier server is never reused; delete or rename it in 1Password, then run this again"
                )));
            }
            return Ok(Standing {
                vault: false,
                token_item: false,
                items: Vec::new(),
                login_keys: Vec::new(),
            });
        };
        if self.mode == OpMode::Writes {
            return Err(cannot_read(server));
        }
        let items = self.titles(vault.as_str())?;
        // The operator item is in vault `drydock`, so it is there once drydock has started.
        let drydock = self.titles(OPERATOR_VAULT)?.unwrap_or_default();
        let token_item = drydock.contains(&token_title(server).as_str().to_owned());
        match (items, token_item) {
            (None, true) => Err(Error::failure(format!(
                "the vault {vault} is not in 1Password but its token item is: drydock cannot make the account read a new vault; delete the token item and the service account {account}, then run this again"
            ))),
            (items, token_item) => Ok(Standing {
                vault: items.is_some(),
                token_item,
                items: items.unwrap_or_default(),
                login_keys: Vec::new(),
            }),
        }
    }

    /// What a destroy has to remove, by titles: the server's vault, its token item and the
    /// login keys of `apps`. It refuses no state a destroy cleans (a vault with no token item,
    /// a token item with no vault, a vault of an earlier server). It proves the account before any absence counts:
    /// with another 1Password account selected everything would read as gone, and the files
    /// would forget what is still there.
    pub fn holdings(&self, server: &ServerName, apps: &[AppName]) -> Result<Standing> {
        if self.mode == OpMode::Writes {
            return Err(cannot_read(server));
        }
        let items = self.titles(vault_name(server).as_str())?;
        let drydock = self
            .titles(OPERATOR_VAULT)?
            .filter(|titles| titles.iter().any(|t| t == OPERATOR_ITEM))
            .ok_or_else(|| {
                Error::failure(format!(
                    "1Password does not list the item \"{OPERATOR_ITEM}\" in vault {OPERATOR_VAULT}: drydock may be reading another 1Password account; nothing was deleted"
                ))
            })?;
        // `op item delete <title>` cannot choose between two items of one title.
        let held = |title: &str| match drydock.iter().filter(|t| *t == title).count() {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Error::failure(format!(
                "vault {OPERATOR_VAULT} holds two items titled \"{title}\": delete one in 1Password, then run this again"
            ))),
        };
        let token_item = held(token_title(server).as_str())?;
        let mut login_keys = Vec::new();
        for app in apps {
            if held(login_key_title(server, app).as_str())? {
                login_keys.push(app.clone());
            }
        }
        Ok(Standing {
            vault: items.is_some(),
            token_item,
            items: items.unwrap_or_default(),
            login_keys,
        })
    }

    pub fn delete_token(&self, server: &ServerName) -> Result<()> {
        let deleted = self.delete_item(OPERATOR_VAULT, token_title(server).as_str());
        self.done_if_gone(server, &[], deleted, |held| !held.token_item)
    }

    pub fn delete_login_key(&self, server: &ServerName, app: &AppName) -> Result<()> {
        let deleted = self.delete_item(OPERATOR_VAULT, login_key_title(server, app).as_str());
        let apps = [app.clone()];
        self.done_if_gone(server, &apps, deleted, |held| held.login_keys.is_empty())
    }

    pub fn delete_vault_of(&self, server: &ServerName) -> Result<()> {
        let deleted = self.delete_vault(vault_name(server).as_str());
        self.done_if_gone(server, &[], deleted, |held| !held.vault)
    }

    // A delete that failed is done all the same when the object is not there to be found: it
    // went between the read and the call, and what `op` says of a missing object is its own words.
    fn done_if_gone(
        &self,
        server: &ServerName,
        apps: &[AppName],
        deleted: Result<()>,
        gone: impl Fn(&Standing) -> bool,
    ) -> Result<()> {
        let Err(failed) = deleted else {
            return Ok(());
        };
        match self.holdings(server, apps) {
            Ok(held) if gone(&held) => Ok(()),
            _ => Err(failed),
        }
    }

    // The titles in a vault, or `None` when `op` says the vault is not there.
    fn titles(&self, vault: &str) -> Result<Option<Vec<String>>> {
        let args = ["item", "list", "--vault", vault, "--format", "json"];
        let out = self.call(&args, &mut |_| {})?;
        if out.status != 0 && not_there(&out.stderr) {
            return Ok(None);
        }
        titles_of(&succeeded(&args, out)?.stdout).map(Some)
    }

    pub fn store_token(&self, server: &ServerName, token: &Secret) -> Result<()> {
        let field = Field {
            label: TOKEN_FIELD,
            value: Some(token),
        };
        self.create_item(OPERATOR_VAULT, token_title(server).as_str(), &[field])
    }

    /// The app's item, every field empty: its owner types the values in 1Password's own app.
    pub fn make_app_item(
        &self,
        server: &ServerName,
        app: &AppName,
        names: &[SecretName],
    ) -> Result<()> {
        let fields: Vec<Field> = names
            .iter()
            .map(|name| Field {
                label: name.as_str(),
                value: None,
            })
            .collect();
        self.create_item(vault_name(server).as_str(), app.as_str(), &fields)
    }

    /// The token kept for a server whose own copy is gone; `None` when the item is not there.
    pub fn token(&self, server: &ServerName) -> Result<Option<Secret>> {
        let Some(item) = self.item(token_title(server).as_str())? else {
            return Ok(None);
        };
        item.into_field(TOKEN_FIELD).map(Some)
    }
}
