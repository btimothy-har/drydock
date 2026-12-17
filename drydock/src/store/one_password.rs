//! The store in 1Password: one Secure Note `settings`, and one Server item per server holding
//! its record as text fields and its state as the attachment `state`. Every item carries the tag
//! `drydock`; a load is two calls (a list, then the items the list names) and a third when
//! a state is wanted.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use drydock_core::error::{Error, Result};
use drydock_core::types::ServerName;
use serde_json::{Value, json};

use super::{
    FIRST_WRITE_NEEDS_A_STATE, SETTINGS_BEFORE_SERVERS, ServerRow, Snapshot, StateFile, Store,
    Want, Write,
};
use crate::model::{ServerFile, Settings};
use crate::op::OpClient;

const SETTINGS_TITLE: &str = "settings";
const SERVER_PREFIX: &str = "server ";
const TAG: &str = "drydock";
const STATE_FIELD: &str = "state";
const MACHINE: &str = "machine";
const SERIAL: &str = "state serial";
const LINEAGE: &str = "state lineage";

#[derive(Clone, Copy)]
enum Kind {
    Text,
    // A value that is not a string (a number, a list), kept as its JSON text.
    Json,
}

// Which field of the model's JSON each labelled field of an item holds.
type Row = (&'static str, &'static [&'static str], Kind);

const SETTINGS: [Row; 9] = [
    ("tailnet", &["tailnet"], Kind::Text),
    ("tag server", &["tags", "server"], Kind::Text),
    ("tag app", &["tags", "app"], Kind::Text),
    ("vultr network", &["vultr", "network"], Kind::Text),
    ("vultr os", &["vultr", "os"], Kind::Text),
    ("default region", &["defaults", "region"], Kind::Text),
    ("default size", &["defaults", "size"], Kind::Text),
    ("cloudflare account", &["cloudflare", "account"], Kind::Text),
    ("cloudflare domains", &["cloudflare", "domains"], Kind::Json),
];

const MACHINE_ROWS: [Row; 5] = [
    ("region", &["region"], Kind::Text),
    ("size", &["size"], Kind::Text),
    ("image", &["image"], Kind::Text),
    ("service account", &["secret_service_account"], Kind::Text),
    ("host key", &["host_key"], Kind::Text),
];

const APP_ROWS: [Row; 5] = [
    ("port", &["port"], Kind::Json),
    ("private", &["private"], Kind::Text),
    ("public", &["public"], Kind::Text),
    ("secrets", &["secrets"], Kind::Json),
    ("login key", &["login_key"], Kind::Text),
];

const APP_SECTION: &str = "app ";

/// A text field of an item: `(section, label)` and its value.
type Fields = BTreeMap<(String, String), String>;

#[derive(Default)]
struct Known {
    // What a write needs of the last load or save: the settings (the tailnet names a server's
    // URL) and the fields each item holds (so an edit deletes those the record no longer has).
    settings: Option<Settings>,
    items: BTreeMap<String, BTreeSet<(String, String)>>,
}

pub struct OnePasswordStore {
    op: OpClient,
    known: Mutex<Known>,
}

impl OnePasswordStore {
    pub fn new(op: OpClient) -> OnePasswordStore {
        OnePasswordStore {
            op,
            known: Mutex::new(Known::default()),
        }
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // Writes `fields` to the item `title`: an edit when the last load or save saw the item, a
    // creation (with the fields `create_with`) when it did not.
    fn put(
        &self,
        title: &str,
        category: &str,
        fields: &Fields,
        create_with: &[String],
        state: Option<&StateFile>,
    ) -> Result<()> {
        let mut assignments: Vec<String> = fields
            .iter()
            .map(|((section, label), text)| format!("{section}.{label}[text]={text}"))
            .collect();
        let file = state.map(|state| move || state.secret());
        let file = file.as_ref().map(|f| f as &dyn Fn() -> _);
        let held = self.known().items.get(title).cloned();
        let mut next: BTreeSet<_> = fields.keys().cloned().collect();
        if let Some(held) = held {
            // The marks of the state outlive a write that carries none.
            let gone = held
                .iter()
                .filter(|key| !fields.contains_key(*key) && !is_mark(key));
            assignments.extend(gone.map(|(section, label)| format!("{section}.{label}[delete]")));
            next.extend(held.into_iter().filter(is_mark));
            self.op.edit_record(title, &assignments, file)?;
        } else {
            let mut all = create_with.to_vec();
            all.append(&mut assignments);
            self.op.create_record(category, title, &all, file)?;
        }
        self.known().items.insert(title.to_owned(), next);
        Ok(())
    }
}

fn is_mark((section, label): &(String, String)) -> bool {
    section == MACHINE && (label == SERIAL || label == LINEAGE)
}

fn flatten(section: &str, value: &Value, rows: &[Row], out: &mut Fields) {
    for (label, path, kind) in rows {
        let Some(found) = path.iter().try_fold(value, |at, key| at.get(*key)) else {
            continue;
        };
        let text = match (kind, found.as_str()) {
            (Kind::Text, Some(text)) => text.to_owned(),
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
    let tagged = listed["tags"]
        .as_array()
        .is_some_and(|tags| tags.iter().any(|tag| tag == TAG));
    let title = listed["title"].as_str().unwrap_or_default();
    tagged && (title == SETTINGS_TITLE || title.starts_with(SERVER_PREFIX))
}

fn unreadable(title: &str, why: impl std::fmt::Display) -> Error {
    Error::failure(format!("the item {title} cannot be read: {why}"))
}

fn settings_of(item: &Item) -> Result<Settings> {
    let mut value = json!({});
    inflate(&item.fields, SETTINGS_TITLE, &SETTINGS, &mut value)?;
    serde_json::from_value(value).map_err(|e| unreadable(&item.title, e))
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
    serde_json::from_value(value).map_err(|e| unreadable(&item.title, e))
}

fn mark<'a>(item: &'a Item, label: &str) -> Result<&'a String> {
    item.fields
        .get(&(MACHINE.to_owned(), label.to_owned()))
        .ok_or_else(|| unreadable(&item.title, format!("it has no {label}")))
}

impl Store for OnePasswordStore {
    fn load(&self, want: &Want) -> Result<Snapshot> {
        let listed: Vec<Value> = self.op.list_items()?.into_iter().filter(ours).collect();
        let items = if listed.is_empty() {
            Vec::new()
        } else {
            self.op.get_items(&listed)?
        };

        let mut settings = None;
        let mut servers = BTreeMap::new();
        let mut known = Known::default();
        for value in &items {
            let item = item_of(value).ok_or_else(|| {
                Error::failure("op item get printed an item without a title, an id and a version")
            })?;
            known
                .items
                .insert(item.title.clone(), item.fields.keys().cloned().collect());
            if item.title == SETTINGS_TITLE {
                settings = Some(settings_of(&item)?);
                continue;
            }
            let name = item.title.strip_prefix(SERVER_PREFIX).unwrap_or_default();
            let name =
                ServerName::try_from(name.to_owned()).map_err(|e| unreadable(&item.title, e))?;
            let row = ServerRow {
                record: record_of(&item)?,
                state_serial: mark(&item, SERIAL)?
                    .parse()
                    .map_err(|_| unreadable(&item.title, "its state serial is not a number"))?,
                state_lineage: mark(&item, LINEAGE)?.clone(),
                version: item.version,
                state: None,
            };
            servers.insert((name, item.id), row);
        }

        let wanted: Vec<&(ServerName, String)> = servers
            .keys()
            .filter(|(name, _)| want.states.contains(name))
            .collect();
        let ids: Vec<&str> = wanted.iter().map(|(_, id)| id.as_str()).collect();
        let files = if ids.is_empty() {
            Vec::new()
        } else {
            self.op.read_files(&ids, STATE_FIELD)?
        };
        let mut states: BTreeMap<ServerName, StateFile> = BTreeMap::new();
        for ((name, _), bytes) in wanted.into_iter().zip(files) {
            states.insert(name.clone(), StateFile::parse(bytes)?);
        }

        known.settings = settings.clone();
        *self.known() = known;
        Ok(Snapshot {
            settings,
            servers: servers
                .into_iter()
                .map(|((name, _), mut row)| {
                    row.state = states.remove(&name);
                    (name, row)
                })
                .collect(),
        })
    }

    fn write(&self, write: Write) -> Result<()> {
        let title = format!("{SERVER_PREFIX}{}", write.server);
        let mut fields = server_fields(&write.record);
        if let Some(state) = &write.state {
            let machine = |label: &str| (MACHINE.to_owned(), label.to_owned());
            fields.insert(machine(SERIAL), state.serial().to_string());
            fields.insert(machine(LINEAGE), state.lineage().to_owned());
        }
        let created = !self.known().items.contains_key(&title);
        if created && write.state.is_none() {
            return Err(Error::failure(FIRST_WRITE_NEEDS_A_STATE));
        }
        let mut create_with = Vec::new();
        if created {
            let known = self.known();
            let settings = known
                .settings
                .as_ref()
                .ok_or_else(|| Error::failure(SETTINGS_BEFORE_SERVERS))?;
            create_with.push(format!(
                "URL={}.{}",
                write.server.as_str(),
                settings.tailnet.as_str()
            ));
        }
        self.put(
            &title,
            "Server",
            &fields,
            &create_with,
            write.state.as_ref(),
        )
    }

    fn save_settings(&self, settings: &Settings) -> Result<()> {
        let fields = settings_fields(settings);
        self.put(SETTINGS_TITLE, "Secure Note", &fields, &[], None)?;
        self.known().settings = Some(settings.clone());
        Ok(())
    }

    fn forget(&self, server: &ServerName) -> Result<()> {
        let title = format!("{SERVER_PREFIX}{server}");
        self.op.remove_record(&title)?;
        self.known().items.remove(&title);
        Ok(())
    }
}
