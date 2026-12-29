//! What 1Password holds for one server: each app's login key item and the item of the token that
//! reads the app's Environment. The names
//! are fixed here, so every piece that reads or deletes these objects finds them by the same
//! words.

use std::collections::{BTreeMap, BTreeSet};

use drydock_core::error::{Error, Result};
use drydock_core::process::Secret;
use drydock_core::types::{AppName, DeployKey, EnvironmentId, ItemTitle, ServerName};
use serde_json::Value;

use super::items::{Assign, TAG, is_tagged, made_id};
use super::{Item, OpClient};

// What the title of every login key item of a server starts with.
fn login_key_prefix(server: &ServerName) -> String {
    format!("login key {server} ")
}

const PUBLIC_KEY: &str = "public key";

/// The items of the vault titled as one app's login key. `op` makes a second item of a title
/// without a word, so they are told apart by their category and named by their ids.
#[derive(Debug, Default)]
pub struct LoginKeyItems {
    /// The SSH Key item drydock had 1Password make.
    pub ssh_key: Option<String>,
    /// The note in which drydock 0.7.0 and older kept the pair, its private half as a file.
    pub note: Option<String>,
    /// Whether the owner has an item of that title, which drydock never uses or deletes.
    pub foreign: bool,
}

// ASSUMPTION, from the help pages of `op` 2.43.0 (a real account must confirm): a listing gives
// the category of an SSH Key item as `SSH_KEY`, in capitals like `SECURE_NOTE`.
fn is_ssh_key(listed: &Value) -> bool {
    listed["category"]
        .as_str()
        .is_some_and(|category| category.to_ascii_uppercase().starts_with("SSH"))
}

/// The server and the app whose login key the item is an old note of, as the vault's list gives
/// it; none for any other item.
pub fn login_note_of(listed: &Value) -> Option<(ServerName, AppName)> {
    let names = listed["title"].as_str()?.strip_prefix("login key ")?;
    let (server, app) = names.split_once(' ')?;
    if !is_tagged(listed) || is_ssh_key(listed) {
        return None;
    }
    Some((
        ServerName::try_from(server.to_owned()).ok()?,
        AppName::try_from(app.to_owned()).ok()?,
    ))
}

/// The item that holds an app's login key, in the vault.
pub fn login_key_title(server: &ServerName, app: &AppName) -> ItemTitle {
    ItemTitle::try_from(format!("{}{app}", login_key_prefix(server)))
        .expect("a prefixed name is plain text")
}

const TOKEN_PREFIX: &str = "service account ";

/// The item that holds the token of an app's service account, in the vault.
pub fn token_title(server: &ServerName, app: &AppName) -> ItemTitle {
    ItemTitle::try_from(format!("{TOKEN_PREFIX}{server} {app}"))
        .expect("a prefixed name is plain text")
}

const TOKEN_SECTION: &str = "service account";
const ENVIRONMENT: &str = "environment";

/// A kept token, with the Environment it was given for.
pub struct KeptToken {
    pub environment: EnvironmentId,
    pub token: Secret,
}

/// Whether `item`, listed or read, holds the token of an app's service account.
pub fn is_kept_token(item: &Value) -> bool {
    is_tagged(item) && app_of_token(item).is_some()
}

/// The app a kept token is for and the Environment it was given for, of the item as it was read;
/// none for an item that is not as drydock keeps it.
pub fn kept_for(item: &Value) -> Option<((ServerName, AppName), EnvironmentId)> {
    Some((app_of_token(item)?, environment_of(item)?))
}

fn app_of_token(item: &Value) -> Option<(ServerName, AppName)> {
    let names = item["title"].as_str()?.strip_prefix(TOKEN_PREFIX)?;
    let (server, app) = names.split_once(' ')?;
    Some((
        ServerName::try_from(server.to_owned()).ok()?,
        AppName::try_from(app.to_owned()).ok()?,
    ))
}

fn environment_of(item: &Value) -> Option<EnvironmentId> {
    let field = (item["fields"].as_array()?.iter()).find(|field| field["label"] == ENVIRONMENT)?;
    EnvironmentId::try_from(field["value"].as_str()?.to_owned()).ok()
}

impl OpClient {
    /// Keeps the token of the app's service account with the id of the Environment it reads, in
    /// one write, in place of the one kept before. The token is the item's attachment, the only
    /// way a value reaches `op` in no argument.
    pub fn keep_token(&self, server: &ServerName, app: &AppName, kept: &KeptToken) -> Result<()> {
        let title = token_title(server, app);
        let assigns = [Assign::Text {
            section: TOKEN_SECTION,
            label: ENVIRONMENT,
            value: kept.environment.as_str(),
        }];
        match self.own_item_titled(&title)? {
            Some(id) => self.edit_own_item(&id, &assigns, Some(&kept.token)),
            None => self
                .create_own_item("Secure Note", title.as_str(), &assigns, Some(&kept.token))
                .map(drop),
        }
    }

    /// The kept tokens of a server's apps, by one list of the vault and one read each of the
    /// items' fields and of their attachments. An item without an Environment's id or a token is
    /// refused by its title.
    pub fn kept_tokens(&self, server: &ServerName) -> Result<BTreeMap<AppName, KeptToken>> {
        let app_of = |item: &Value| {
            app_of_token(item)
                .filter(|(of, _)| of == server)
                .map(|(_, app)| app)
        };
        let listed: Vec<Value> = self
            .list_own_items()?
            .into_iter()
            .filter(|item| is_tagged(item) && app_of(item).is_some())
            .collect();
        if listed.is_empty() {
            return Ok(BTreeMap::new());
        }
        let items = self.get_own_items(&listed)?;
        let ids: Vec<&str> = items
            .iter()
            .filter_map(|item| item["id"].as_str())
            .collect();
        let files = self.read_state_files(&ids)?;
        let mut kept = BTreeMap::new();
        for (item, file) in items.iter().zip(files) {
            let Some(app) = app_of(item) else { continue };
            let title = token_title(server, &app);
            let environment = environment_of(item);
            let token = String::from_utf8(file)
                .ok()
                .and_then(|text| Secret::token(text).ok());
            let (Some(environment), Some(token)) = (environment, token) else {
                return Err(Error::failure(format!(
                    "the item \"{title}\" in vault {} is not as drydock keeps it: delete it in 1Password, then give the token again on the app's page",
                    self.vault()
                )));
            };
            if kept.insert(app, KeptToken { environment, token }).is_some() {
                return Err(self.held_twice(&title));
            }
        }
        Ok(kept)
    }

    fn held_twice(&self, title: &ItemTitle) -> Error {
        Error::failure(format!(
            "vault {} holds two items titled \"{title}\": delete one in 1Password, then run this again",
            self.vault()
        ))
    }

    // The id of the one item of that title drydock tagged. An item of the title the owner made
    // (untagged) is never touched, and never counted.
    fn own_item_titled(&self, title: &ItemTitle) -> Result<Option<String>> {
        let items: Vec<Value> = self
            .list_own_items()?
            .into_iter()
            .filter(|listed| is_tagged(listed) && listed["title"] == title.as_str())
            .collect();
        match items.as_slice() {
            [] => Ok(None),
            [item] => item["id"]
                .as_str()
                .map(|id| Some(id.to_owned()))
                .ok_or_else(|| Error::failure("op item list printed an item without an id")),
            _ => Err(self.held_twice(title)),
        }
    }

    /// The items titled as the app's login key, by one list of the vault. Two of one kind that
    /// drydock tagged are refused: which of them the server knows would be a guess.
    pub fn login_key_items(&self, server: &ServerName, app: &AppName) -> Result<LoginKeyItems> {
        let title = login_key_title(server, app);
        let mut found = LoginKeyItems::default();
        for listed in self.list_own_items()? {
            if listed["title"] != title.as_str() {
                continue;
            }
            if !is_tagged(&listed) {
                found.foreign = true;
                continue;
            }
            let id = (listed["id"].as_str())
                .ok_or_else(|| Error::failure("op item list printed an item without an id"))?;
            let kind = if is_ssh_key(&listed) {
                &mut found.ssh_key
            } else {
                &mut found.note
            };
            if kind.replace(id.to_owned()).is_some() {
                return Err(self.held_twice(&title));
            }
        }
        Ok(found)
    }

    /// The public half of the login key in the item with the id `id`, of either kind.
    pub fn public_key_of(&self, id: &str, title: &ItemTitle) -> Result<DeployKey> {
        self.item(id)?
            .as_ref()
            .and_then(|item: &Item| item.field(PUBLIC_KEY).ok()?.deploy_key().ok())
            .ok_or_else(|| {
                Error::failure(format!(
                    "the item \"{title}\" holds no public key: delete it in 1Password, then run this again"
                ))
            })
    }

    /// Has 1Password make the app's pair as an SSH Key item, which its agent offers to the
    /// owner's ssh, and gives the public half. The private half is not asked for.
    ///
    /// ASSUMPTION, from the help pages of `op` 2.43.0 (a real account must confirm): `--tags`
    /// and `--format json` go with `--ssh-generate-key`.
    pub fn make_login_key(&self, server: &ServerName, app: &AppName) -> Result<DeployKey> {
        let title = login_key_title(server, app);
        let made = self.checked(&[
            "item",
            "create",
            "--category",
            "ssh",
            "--title",
            title.as_str(),
            "--vault",
            self.vault(),
            "--tags",
            TAG,
            "--ssh-generate-key",
            "ed25519",
            "--format",
            "json",
        ])?;
        self.public_key_of(&made_id(&made.stdout)?, &title)
    }

    /// Deletes the app's login key: the SSH Key item, the old note, or both, by their ids. An
    /// item of that title the owner made (untagged) is never touched, and never counted.
    pub fn delete_login_key(&self, server: &ServerName, app: &AppName) -> Result<()> {
        let items = self.login_key_items(server, app)?;
        [items.note, items.ssh_key]
            .iter()
            .flatten()
            .try_for_each(|id| self.remove_own_item(id))
    }

    /// Deletes the old note of the app's login key, when there is an SSH Key item in its place.
    pub fn delete_login_note(&self, server: &ServerName, app: &AppName) -> Result<()> {
        match self.login_key_items(server, app)? {
            LoginKeyItems { note: None, .. } => Ok(()),
            LoginKeyItems {
                note: Some(note),
                ssh_key: Some(_),
                ..
            } => self.remove_own_item(&note),
            LoginKeyItems { ssh_key: None, .. } => Err(Error::failure(format!(
                "1Password holds no SSH Key item \"{}\", so the old one is kept: run the same command again",
                login_key_title(server, app)
            ))),
        }
    }

    /// Deletes the token kept for the app, by the same rule.
    pub fn delete_token(&self, server: &ServerName, app: &AppName) -> Result<()> {
        match self.own_item_titled(&token_title(server, app))? {
            Some(id) => self.remove_own_item(&id),
            None => Ok(()),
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
