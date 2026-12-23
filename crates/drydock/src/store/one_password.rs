//! The store in 1Password: one Secure Note `settings`, one Server item per server and one Secure
//! Note `volume <name>` per volume, each holding its record as text fields and its state as the
//! attachment `state`, the Secure Note `personal` the person fills in, and one Secure Note
//! `mac <name>` per Mac, the record of that Mac's own toolchain. Every item carries the
//! tag `drydock`; a load is two calls (a list, then the items the list names) and a third when a
//! state is wanted.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;
use std::sync::{Mutex, MutexGuard, PoisonError};

use drydock_core::error::{Error, Result};
use drydock_core::types::{MacName, ServerName, VolumeName};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::Row as Stored;
use super::{
    FIRST_VOLUME_WRITE_NEEDS_A_STATE, FIRST_WRITE_NEEDS_A_STATE, LOAD_BEFORE_WRITING,
    SETTINGS_BEFORE_SERVERS, ServerRow, Snapshot, StateFile, Store, VolumeRow, VolumeWrite, Want,
    Write, refuse_stale, refuse_without_the_volume,
};
use crate::model::{MacFile, Personal, ServerFile, Settings, VolumeFile};
use crate::op::OpClient;
use crate::op::items::{Assign, is_tagged};

const SETTINGS_TITLE: &str = "settings";
const SERVER_PREFIX: &str = "server ";
const VOLUME_PREFIX: &str = "volume ";
const PERSONAL_TITLE: &str = "personal";
const MAC_PREFIX: &str = "mac ";
const GIT: &str = "git";
const MACHINE: &str = "machine";
const PRIVATE: &str = "private";
const VOLUME: &str = "volume";
const SERIAL: &str = "state serial";
const LINEAGE: &str = "state lineage";

#[derive(Clone, Copy)]
enum Kind {
    Text,
    // A value that is not a string (a number, a list), kept as its JSON text.
    Json,
    // A list of words, kept as one text of them joined by commas, as a person edits it.
    List,
}

// Which field of the model's JSON each labelled field of an item holds.
type Row = (&'static str, &'static [&'static str], Kind);

const SETTINGS: [Row; 7] = [
    ("tailnet", &["tailnet"], Kind::Text),
    ("tag server", &["tags", "server"], Kind::Text),
    ("tag app", &["tags", "app"], Kind::Text),
    ("vultr network", &["vultr", "network"], Kind::Text),
    ("vultr os", &["vultr", "os"], Kind::Text),
    ("default region", &["defaults", "region"], Kind::Text),
    ("default size", &["defaults", "size"], Kind::Text),
];

const MACHINE_ROWS: [Row; 10] = [
    ("region", &["region"], Kind::Text),
    ("size", &["size"], Kind::Text),
    ("image", &["image"], Kind::Text),
    ("service account", &["secret_service_account"], Kind::Text),
    ("host key", &["host_key"], Kind::Text),
    ("tailnet device", &["device_id"], Kind::Text),
    ("volume", &["volume", "name"], Kind::Text),
    ("volume instance", &["volume", "instance"], Kind::Text),
    ("profiles", &["profiles"], Kind::List),
    ("packages", &["packages"], Kind::List),
];

const VOLUME_ROWS: [Row; 6] = [
    ("region", &["region"], Kind::Text),
    ("size", &["size_gb"], Kind::Json),
    ("kind", &["kind"], Kind::Text),
    ("mount_id", &["mount_id"], Kind::Text),
    ("instance", &["instance"], Kind::Text),
    ("server", &["server"], Kind::Text),
];

const APP_ROWS: [Row; 5] = [
    ("port", &["port"], Kind::Json),
    ("private", &["private"], Kind::Text),
    ("public", &["public"], Kind::Text),
    ("secrets", &["secrets"], Kind::Json),
    ("login key", &["login_key"], Kind::Text),
];

const PERSONAL_ROWS: [Row; 3] = [
    ("name", &["name"], Kind::Text),
    ("email", &["email"], Kind::Text),
    ("signing key", &["signing_key"], Kind::Text),
];

const MAC_ROWS: [Row; 2] = [
    ("profiles", &["profiles"], Kind::List),
    ("packages", &["packages"], Kind::List),
];

const PRIVATE_ROWS: [Row; 2] = [
    ("port", &["port"], Kind::Text),
    ("forwards", &["forwards"], Kind::List),
];

const APP_SECTION: &str = "app ";

/// A text field of an item: `(section, label)` and its value.
type Fields = BTreeMap<(String, String), String>;

// What the last load saw of the vault, which a write needs: the settings (the tailnet names a
// server's URL) and, for each item drydock made, its id and the fields of drydock's own it holds
// (so an edit deletes those the record no longer has and a write knows an item exists). An item
// is only ever changed by that id: a title may be an item the owner made.
#[derive(Default)]
struct Known {
    settings: Option<Settings>,
    items: BTreeMap<String, Own>,
}

struct Own {
    id: String,
    fields: BTreeSet<(String, String)>,
    // The serial and lineage of the state the item holds, for a server's or a volume's item: what
    // a write is held against (`refuse_stale`). The settings item holds no state.
    marks: Option<(u64, String)>,
}

pub struct OnePasswordStore {
    op: OpClient,
    // `None` until the first load.
    known: Mutex<Option<Known>>,
}

struct Put<'a> {
    title: &'a str,
    category: &'a str,
    fields: &'a Fields,
    // Set for an item that is made, never for one that is edited.
    url: Option<&'a str>,
    state: Option<&'a StateFile>,
}

impl OnePasswordStore {
    pub fn new(op: OpClient) -> OnePasswordStore {
        OnePasswordStore {
            op,
            known: Mutex::new(None),
        }
    }

    fn known(&self) -> MutexGuard<'_, Option<Known>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // Writes `fields` to the item: an edit when the last load saw it, a creation when it did not.
    fn put(&self, known: &mut Known, put: Put) -> Result<()> {
        let Put {
            title,
            category,
            fields,
            url,
            state,
        } = put;
        let mut assigns: Vec<Assign> = fields
            .iter()
            .map(|((section, label), value)| Assign::Text {
                section,
                label,
                value,
            })
            .collect();
        let secret = state.map(StateFile::secret);
        // The marks of the state outlive a write that carries none, in the item and here.
        let marks = state
            .map(|state| (state.serial(), state.lineage().to_owned()))
            .or_else(|| known.items.get(title).and_then(|held| held.marks.clone()));
        let mut next: BTreeSet<_> = fields.keys().cloned().collect();
        let id = if let Some(held) = known.items.get(title) {
            for key in held.fields.iter().filter(|key| !fields.contains_key(*key)) {
                // The marks of the state outlive a write that carries none.
                if is_mark(title, key) {
                    next.insert(key.clone());
                } else {
                    assigns.push(Assign::Delete {
                        section: &key.0,
                        label: &key.1,
                    });
                }
            }
            self.op.edit_own_item(&held.id, &assigns, secret.as_ref())?;
            held.id.clone()
        } else {
            if let Some(url) = url {
                assigns.insert(0, Assign::Url(url));
            }
            self.op
                .create_own_item(category, title, &assigns, secret.as_ref())?
        };
        known.items.insert(
            title.to_owned(),
            Own {
                id,
                fields: next,
                marks,
            },
        );
        Ok(())
    }

    // Whether the item `title` is new, after the two refusals a write of its row meets: a first
    // write needs a state, and a state is held against the one the item has.
    fn check_write(
        known: &Known,
        title: &str,
        name: &impl Display,
        first_write_needs_a_state: &str,
        state: Option<&StateFile>,
    ) -> Result<bool> {
        let created = !known.items.contains_key(title);
        if created && state.is_none() {
            return Err(Error::failure(first_write_needs_a_state));
        }
        if let (
            Some(state),
            Some(Own {
                marks: Some(held), ..
            }),
        ) = (state, known.items.get(title))
        {
            refuse_stale(name, (held.0, &held.1), state)?;
        }
        Ok(created)
    }

    // Removes the item `title` when the last load saw it as drydock's own: an item of that title
    // that the load did not see as such (untagged, or not listed) is not in `known`, so it is left
    // alone.
    fn remove(&self, title: &str) -> Result<()> {
        let mut guard = self.known();
        let known = guard
            .as_mut()
            .ok_or_else(|| Error::failure(LOAD_BEFORE_WRITING))?;
        if let Some(own) = known.items.get(title) {
            self.op.remove_own_item(&own.id)?;
            known.items.remove(title);
        }
        Ok(())
    }

    // One call that reads the attachment of the item `id` and fails unless it is the state just
    // written: the marks are fields of the item, and only the attachment can differ from them.
    // The folder of a run is cleared only once this has passed.
    fn read_back(&self, id: &str, name: &impl Display, written: &StateFile) -> Result<()> {
        let files = self.op.read_state_files(&[id])?;
        if files.first().is_some_and(|read| read == written.bytes()) {
            Ok(())
        } else {
            Err(Error::failure(format!(
                "1Password does not hold the state that was written for {name}: its item reads back another"
            )))
        }
    }
}

// Whether `(section, label)` is a mark of the state, in the item titled `title`.
fn is_mark(title: &str, (section, label): &(String, String)) -> bool {
    let at = if title.starts_with(VOLUME_PREFIX) {
        VOLUME
    } else {
        MACHINE
    };
    section == at && (label == SERIAL || label == LINEAGE)
}

// The fields drydock writes: only these are deleted from an item, whatever an owner added. Which
// rows an item has depends on its kind, so a section of another kind's name on it is the owner's.
fn owned(title: &str, section: &str, label: &str) -> bool {
    let rows: &[Row] = if title == SETTINGS_TITLE && section == SETTINGS_TITLE {
        &SETTINGS
    } else if title == PERSONAL_TITLE && section == GIT {
        &PERSONAL_ROWS
    } else if title.starts_with(MAC_PREFIX) && section == MACHINE {
        &MAC_ROWS
    } else if title.starts_with(MAC_PREFIX) && section == PRIVATE {
        &PRIVATE_ROWS
    } else if title.starts_with(VOLUME_PREFIX) && section == VOLUME {
        &VOLUME_ROWS
    } else if title.starts_with(SERVER_PREFIX) && section == MACHINE {
        &MACHINE_ROWS
    } else if title.starts_with(SERVER_PREFIX) && section.starts_with(APP_SECTION) {
        &APP_ROWS
    } else {
        &[]
    };
    rows.iter().any(|(name, _, _)| *name == label)
        || is_mark(title, &(section.to_owned(), label.to_owned()))
}

fn flatten(section: &str, value: &Value, rows: &[Row], out: &mut Fields) {
    for (label, path, kind) in rows {
        let Some(found) = path.iter().try_fold(value, |at, key| at.get(*key)) else {
            continue;
        };
        let text = match (kind, found.as_str()) {
            (Kind::Text, Some(text)) => text.to_owned(),
            (Kind::List, _) => (found.as_array().into_iter().flatten())
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", "),
            _ => found.to_string(),
        };
        out.insert((section.to_owned(), (*label).to_owned()), text);
    }
}

// The reverse of `flatten`: the model's JSON that the fields of `section` hold.
fn inflate(fields: &Fields, section: &str, rows: &[Row], into: &mut Value) -> Result<()> {
    for (label, path, kind) in rows {
        let Some(text) = fields.get(&(section.to_owned(), (*label).to_owned())) else {
            continue;
        };
        let value = match kind {
            Kind::Text => Value::String(text.clone()),
            Kind::List => (text.split(','))
                .map(str::trim)
                .filter(|word| !word.is_empty())
                .map(|word| Value::String(word.to_owned()))
                .collect(),
            Kind::Json => serde_json::from_str(text).map_err(|_| {
                Error::failure(format!("the field {label} of {section} is not JSON"))
            })?,
        };
        let mut at = &mut *into;
        for key in *path {
            at = &mut at[*key];
        }
        *at = value;
    }
    Ok(())
}

fn settings_fields(settings: &Settings) -> Fields {
    let mut fields = Fields::new();
    let value = serde_json::to_value(settings).expect("settings serialize");
    flatten(SETTINGS_TITLE, &value, &SETTINGS, &mut fields);
    fields
}

fn server_fields(record: &ServerFile) -> Fields {
    let mut fields = Fields::new();
    let value = serde_json::to_value(record).expect("a server record serializes");
    flatten(MACHINE, &value, &MACHINE_ROWS, &mut fields);
    for (app, app_value) in value["apps"].as_object().into_iter().flatten() {
        flatten(
            &format!("{APP_SECTION}{app}"),
            app_value,
            &APP_ROWS,
            &mut fields,
        );
    }
    fields
}

fn volume_fields(record: &VolumeFile) -> Fields {
    let mut fields = Fields::new();
    let value = serde_json::to_value(record).expect("a volume record serializes");
    flatten(VOLUME, &value, &VOLUME_ROWS, &mut fields);
    fields
}

fn mac_fields(record: &MacFile) -> Fields {
    let mut fields = Fields::new();
    let value = serde_json::to_value(record).expect("the Mac's record serializes");
    flatten(MACHINE, &value, &MAC_ROWS, &mut fields);
    flatten(PRIVATE, &value, &PRIVATE_ROWS, &mut fields);
    fields
}

// The fields that say which state an item holds, for the item of a row of `section`.
fn marked(mut fields: Fields, section: &str, state: Option<&StateFile>) -> Fields {
    if let Some(state) = state {
        let at = |label: &str| (section.to_owned(), label.to_owned());
        fields.insert(at(SERIAL), state.serial().to_string());
        fields.insert(at(LINEAGE), state.lineage().to_owned());
    }
    fields
}

struct Item {
    id: String,
    title: String,
    version: u32,
    fields: Fields,
}

fn item_of(value: &Value) -> Option<Item> {
    let text = |v: &Value, key: &str| v.get(key)?.as_str().map(str::to_owned);
    let fields = value["fields"]
        .as_array()?
        .iter()
        .filter_map(|f| {
            let section = text(f.get("section")?, "label")?;
            Some(((section, text(f, "label")?), text(f, "value")?))
        })
        .collect();
    Some(Item {
        id: text(value, "id")?,
        title: text(value, "title")?,
        version: u32::try_from(value["version"].as_u64()?).ok()?,
        fields,
    })
}

fn ours(listed: &Value) -> bool {
    let title = listed["title"].as_str().unwrap_or_default();
    is_tagged(listed)
        && (title == SETTINGS_TITLE
            || title == PERSONAL_TITLE
            || title.starts_with(MAC_PREFIX)
            || title.starts_with(SERVER_PREFIX)
            || title.starts_with(VOLUME_PREFIX))
}

fn unreadable(title: &str, why: impl std::fmt::Display) -> Error {
    Error::failure(format!("the item {title} cannot be read: {why}"))
}

// What an item reads as. The message of serde quotes the value a field holds when the model
// refuses it, which can be a secret pasted in the wrong field, so the error says which field
// was refused and never the message.
fn read_item<T: DeserializeOwned>(item: &Item, what: &str, value: Value) -> Result<T> {
    serde_json::from_value(value).map_err(|refused| {
        let message = refused.to_string();
        // A list field's value is quoted one word at a time.
        let quotes = |text: &str| {
            message.contains(&format!("{text:?}"))
                || (text.split(',').map(str::trim))
                    .any(|word| !word.is_empty() && message.contains(&format!("{word:?}")))
        };
        let field = item
            .fields
            .iter()
            .filter(|((section, label), _)| owned(&item.title, section, label))
            .find(|(_, text)| quotes(text));
        match field {
            Some(((section, label), _)) => unreadable(
                &item.title,
                format!("the field {label} of {section} is not valid"),
            ),
            None => unreadable(&item.title, format!("its fields do not make {what}")),
        }
    })
}

fn settings_of(item: &Item) -> Result<Settings> {
    let mut value = json!({});
    inflate(&item.fields, SETTINGS_TITLE, &SETTINGS, &mut value)?;
    read_item(item, "the settings", value)
}

// An item the person fills in by hand, read so that it never fails the load: only the command
// that needs it reads it. An empty field is not set; fields that fail their check are kept as
// the refusal that command raises.
fn by_hand<T: DeserializeOwned>(item: &Item, sections: &[(&str, &[Row])], what: &str) -> Result<T> {
    let filled: Fields = (item.fields.iter())
        .filter(|(_, text)| !text.trim().is_empty())
        .map(|(key, text)| (key.clone(), text.clone()))
        .collect();
    let mut value = json!({});
    for (section, rows) in sections {
        inflate(&filled, section, rows, &mut value)?;
    }
    read_item(item, what, value)
}

// A refused signing key keeps the name and email, which a server reads without it.
fn personal_of(item: &Item) -> Personal {
    let read = |rows: &[Row]| by_hand::<Personal>(item, &[(GIT, rows)], "the personal item");
    read(&PERSONAL_ROWS).unwrap_or_else(|refused| match read(&PERSONAL_ROWS[..2]) {
        Ok(personal) => Personal {
            signing_refused: Some(refused.message),
            ..personal
        },
        Err(refused) => Personal {
            refused: Some(refused.message),
            ..Personal::default()
        },
    })
}

fn mac_of(item: &Item) -> MacFile {
    let sections: [(&str, &[Row]); 2] = [(MACHINE, &MAC_ROWS), (PRIVATE, &PRIVATE_ROWS)];
    by_hand(item, &sections, "the Mac's record").unwrap_or_else(|refused| MacFile {
        refused: Some(refused.message),
        ..MacFile::default()
    })
}

fn record_of(item: &Item) -> Result<ServerFile> {
    let mut value = json!({ "apps": {} });
    inflate(&item.fields, MACHINE, &MACHINE_ROWS, &mut value)?;
    let apps: BTreeSet<&str> = item
        .fields
        .keys()
        .filter_map(|(section, _)| section.strip_prefix(APP_SECTION))
        .collect();
    for app in apps {
        inflate(
            &item.fields,
            &format!("{APP_SECTION}{app}"),
            &APP_ROWS,
            &mut value["apps"][app],
        )?;
    }
    read_item(item, "a server record", value)
}

fn volume_of(item: &Item) -> Result<VolumeFile> {
    let mut value = json!({});
    inflate(&item.fields, VOLUME, &VOLUME_ROWS, &mut value)?;
    read_item(item, "a volume record", value)
}

fn mark<'a>(item: &'a Item, section: &str, label: &str) -> Result<&'a String> {
    item.fields
        .get(&(section.to_owned(), label.to_owned()))
        .ok_or_else(|| unreadable(&item.title, format!("it has no {label}")))
}

// Gives `row` the state in the attachment `bytes` when it is the state the marks say; an
// attachment that is not (a partial edit by hand, an empty file) is no state, and the engine
// decides what a folder's state can do.
fn adopt<R>(row: &mut Stored<R>, bytes: Vec<u8>) {
    let attached = StateFile::parse(bytes).ok();
    let says = attached.as_ref().is_some_and(|state| {
        (state.serial(), state.lineage()) == (row.state_serial, &*row.state_lineage)
    });
    row.attached_serial = attached
        .as_ref()
        .filter(|state| !says && state.lineage() == row.state_lineage)
        .map(StateFile::serial);
    row.state = attached.filter(|_| says);
}

impl Store for OnePasswordStore {
    fn load(&self, want: &Want) -> Result<Snapshot> {
        let mac_title = want.mac.as_ref().map(|name| format!("{MAC_PREFIX}{name}"));
        let listed: Vec<Value> = (self.op.list_own_items()?.into_iter())
            .filter(|v| {
                let title = v["title"].as_str().unwrap_or_default();
                ours(v)
                    && match &mac_title {
                        Some(own) => title == PERSONAL_TITLE || title == own,
                        None => !title.starts_with(MAC_PREFIX),
                    }
            })
            .collect();
        let items = if listed.is_empty() {
            Vec::new()
        } else {
            self.op.get_own_items(&listed)?
        };

        let mut known = Known::default();
        let mut ids = BTreeMap::new();
        let mut servers = BTreeMap::new();
        let mut volume_ids = BTreeMap::new();
        let mut volumes = BTreeMap::new();
        let mut personal = None;
        let mut mac = None;
        for value in &items {
            let item = item_of(value).ok_or_else(|| {
                Error::failure("op item get printed an item without a title, an id and a version")
            })?;
            let own = Own {
                id: item.id.clone(),
                fields: item
                    .fields
                    .keys()
                    .filter(|(s, l)| owned(&item.title, s, l))
                    .cloned()
                    .collect(),
                marks: None,
            };
            if known.items.insert(item.title.clone(), own).is_some() {
                return Err(Error::failure(format!(
                    "vault {} holds two items titled \"{}\": delete one in 1Password, then run this again",
                    self.op.vault(),
                    item.title
                )));
            }
            if item.title == SETTINGS_TITLE {
                known.settings = Some(settings_of(&item)?);
                continue;
            }
            if item.title == PERSONAL_TITLE {
                personal = Some(personal_of(&item));
                continue;
            }
            if item.title.starts_with(MAC_PREFIX) {
                mac = Some(mac_of(&item));
                continue;
            }
            let volume = item.title.starts_with(VOLUME_PREFIX);
            let section = if volume { VOLUME } else { MACHINE };
            let state_serial: u64 = mark(&item, section, SERIAL)?
                .parse()
                .map_err(|_| unreadable(&item.title, "its state serial is not a number"))?;
            let state_lineage = mark(&item, section, LINEAGE)?.clone();
            let version = item.version;
            if let Some(own) = known.items.get_mut(&item.title) {
                own.marks = Some((state_serial, state_lineage.clone()));
            }
            if volume {
                let name = item.title.strip_prefix(VOLUME_PREFIX).unwrap_or_default();
                let name = VolumeName::try_from(name.to_owned())
                    .map_err(|e| unreadable(&item.title, e))?;
                let row = VolumeRow {
                    record: volume_of(&item)?,
                    state_serial,
                    state_lineage,
                    version,
                    state: None,
                    attached_serial: None,
                };
                volume_ids.insert(name.clone(), item.id);
                volumes.insert(name, row);
            } else {
                let name = item.title.strip_prefix(SERVER_PREFIX).unwrap_or_default();
                let name = ServerName::try_from(name.to_owned())
                    .map_err(|e| unreadable(&item.title, e))?;
                let row = ServerRow {
                    record: record_of(&item)?,
                    state_serial,
                    state_lineage,
                    version,
                    state: None,
                    attached_serial: None,
                };
                ids.insert(name.clone(), item.id);
                servers.insert(name, row);
            }
        }

        let server_rows: Vec<_> = servers
            .iter_mut()
            .filter(|(name, _)| want.states.contains(*name))
            .collect();
        let volume_rows: Vec<_> = volumes
            .iter_mut()
            .filter(|(name, _)| want.volume_states.contains(*name))
            .collect();
        let wanted_ids: Vec<&str> = server_rows
            .iter()
            .map(|(name, _)| ids[*name].as_str())
            .chain(
                volume_rows
                    .iter()
                    .map(|(name, _)| volume_ids[*name].as_str()),
            )
            .collect();
        if !wanted_ids.is_empty() {
            let mut files = self.op.read_state_files(&wanted_ids)?.into_iter();
            for ((_, row), bytes) in server_rows.into_iter().zip(files.by_ref()) {
                adopt(row, bytes);
            }
            for ((_, row), bytes) in volume_rows.into_iter().zip(files) {
                adopt(row, bytes);
            }
        }

        let settings = known.settings.clone();
        *self.known() = Some(known);
        Ok(Snapshot {
            settings,
            servers,
            volumes,
            personal,
            mac,
        })
    }

    fn write(&self, write: Write) -> Result<()> {
        let mut guard = self.known();
        let known = guard
            .as_mut()
            .ok_or_else(|| Error::failure(LOAD_BEFORE_WRITING))?;
        let title = format!("{SERVER_PREFIX}{}", write.server);
        let created = Self::check_write(
            known,
            &title,
            &format_args!("server {}", write.server),
            FIRST_WRITE_NEEDS_A_STATE,
            write.state.as_ref(),
        )?;
        let url = match (&known.settings, created) {
            (Some(settings), true) => Some(format!(
                "{}.{}",
                write.server.as_str(),
                settings.tailnet.as_str()
            )),
            (None, true) => return Err(Error::failure(SETTINGS_BEFORE_SERVERS)),
            (_, false) => None,
        };
        let fields = marked(server_fields(&write.record), MACHINE, write.state.as_ref());
        self.put(
            known,
            Put {
                title: &title,
                category: "Server",
                fields: &fields,
                url: url.as_deref(),
                state: write.state.as_ref(),
            },
        )?;
        match &write.state {
            Some(state) => self.read_back(
                &known.items[&title].id,
                &format_args!("server {}", write.server),
                state,
            ),
            None => Ok(()),
        }
    }

    fn save_settings(&self, settings: &Settings) -> Result<()> {
        let mut guard = self.known();
        let known = guard
            .as_mut()
            .ok_or_else(|| Error::failure(LOAD_BEFORE_WRITING))?;
        let fields = settings_fields(settings);
        self.put(
            known,
            Put {
                title: SETTINGS_TITLE,
                category: "Secure Note",
                fields: &fields,
                url: None,
                state: None,
            },
        )?;
        known.settings = Some(settings.clone());
        Ok(())
    }

    fn forget(&self, server: &ServerName) -> Result<()> {
        self.remove(&format!("{SERVER_PREFIX}{server}"))
    }

    fn write_volume(&self, write: VolumeWrite) -> Result<()> {
        let mut guard = self.known();
        let known = guard
            .as_mut()
            .ok_or_else(|| Error::failure(LOAD_BEFORE_WRITING))?;
        if let Some(state) = &write.state {
            refuse_without_the_volume(&write.volume, state)?;
        }
        let title = format!("{VOLUME_PREFIX}{}", write.volume);
        Self::check_write(
            known,
            &title,
            &format_args!("volume {}", write.volume),
            FIRST_VOLUME_WRITE_NEEDS_A_STATE,
            write.state.as_ref(),
        )?;
        let fields = marked(volume_fields(&write.record), VOLUME, write.state.as_ref());
        self.put(
            known,
            Put {
                title: &title,
                category: "Secure Note",
                fields: &fields,
                url: None,
                state: write.state.as_ref(),
            },
        )?;
        match &write.state {
            Some(state) => self.read_back(
                &known.items[&title].id,
                &format_args!("volume {}", write.volume),
                state,
            ),
            None => Ok(()),
        }
    }

    fn forget_volume(&self, volume: &VolumeName) -> Result<()> {
        self.remove(&format!("{VOLUME_PREFIX}{volume}"))
    }

    fn make_personal(&self) -> Result<()> {
        let mut guard = self.known();
        let known = guard
            .as_mut()
            .ok_or_else(|| Error::failure(LOAD_BEFORE_WRITING))?;
        if known.items.contains_key(PERSONAL_TITLE) {
            return Ok(());
        }
        self.put(
            known,
            Put {
                title: PERSONAL_TITLE,
                category: "Secure Note",
                fields: &Fields::new(),
                url: None,
                state: None,
            },
        )
    }

    fn write_mac(&self, name: &MacName, record: &MacFile) -> Result<()> {
        let mut guard = self.known();
        let known = guard
            .as_mut()
            .ok_or_else(|| Error::failure(LOAD_BEFORE_WRITING))?;
        self.put(
            known,
            Put {
                title: &format!("{MAC_PREFIX}{name}"),
                category: "Secure Note",
                fields: &mac_fields(record),
                url: None,
                state: None,
            },
        )
    }
}
