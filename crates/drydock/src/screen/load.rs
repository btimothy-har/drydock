//! Home's rows from the store, and the one thing the unlock worker does: read the operator item,
//! then what the store holds.

use std::fmt::Display;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use drydock_core::error::Result;

use crate::cloudflare;
use crate::model::App;
use crate::op::{Item, OpClient};
use crate::store::{Snapshot, Store, Want};

use super::{AppRow, Cloudflare, Home, ServerRow};

impl Cloudflare {
    /// What the item says, in one `op` call. A read that fails is not a failure of Home: a
    /// malformed item must not lock a person out, so the page says why it cannot be used.
    pub fn read(op: &OpClient) -> Cloudflare {
        match cloudflare::read(op) {
            Ok(Some(kept)) => Cloudflare::Domains(kept.domains),
            Ok(None) => Cloudflare::NotSet,
            Err(error) => Cloudflare::Unreadable(error.message),
        }
    }
}

// What the store alone can say about a server or an app: its state is not checked live.
const NOT_CHECKED: &str = "not checked";

impl Home {
    /// The servers of `snapshot`, with `vault` saying where they were read from.
    pub fn from_snapshot(snapshot: &Snapshot, vault: &str) -> Home {
        let tailnet = snapshot.settings.as_ref().map(|settings| &settings.tailnet);
        let servers = snapshot
            .servers
            .iter()
            .map(|(name, row)| {
                let record = &row.record;
                ServerRow {
                    name: name.to_string(),
                    address: format!("region {}, size {}", record.region, record.size),
                    state: NOT_CHECKED.to_owned(),
                    apps: record
                        .apps
                        .iter()
                        .map(|(app, details)| app_row(app, details, tailnet))
                        .collect(),
                }
            })
            .collect();
        Home {
            vault: vault.to_owned(),
            servers,
            note: None,
            defaults: snapshot
                .settings
                .as_ref()
                .map(|settings| settings.defaults.clone()),
            tailnet: tailnet.cloned(),
            cloudflare: Cloudflare::NotSet,
        }
    }

    /// The Home of what the store holds, which is what `read_home` shows.
    pub fn read(store: &dyn Store, vault: &str) -> Result<Home> {
        Ok(Home::from_snapshot(&store.load(&Want::default())?, vault))
    }
}

fn app_row(name: &impl Display, app: &App, tailnet: Option<&impl Display>) -> AppRow {
    // Public is the wider exposure, so it is the one shown when an app has both.
    let public = app.public.as_ref().map(|host| format!("public   {host}"));
    let private = app.private.as_ref().map(|service| match tailnet {
        Some(tailnet) => format!("private  {service}.{tailnet}"),
        None => format!("private  {service}"),
    });
    AppRow {
        name: name.to_string(),
        address: public.or(private).unwrap_or_default(),
        port: app.port,
        state: NOT_CHECKED.to_owned(),
    }
}

/// The operator item, kept from the one read of it so the engine can use it.
#[derive(Clone, Default)]
pub struct HeldItem(Arc<Mutex<Option<Arc<Item>>>>);

impl HeldItem {
    fn slot(&self) -> MutexGuard<'_, Option<Arc<Item>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn keep(&self, item: Item) {
        *self.slot() = Some(Arc::new(item));
    }

    /// The kept item; when none is kept, what `read` returns, which is then kept.
    pub fn get(&self, read: impl FnOnce() -> Result<Item>) -> Result<Arc<Item>> {
        let mut slot = self.slot();
        if let Some(item) = &*slot {
            return Ok(item.clone());
        }
        let item = Arc::new(read()?);
        *slot = Some(item.clone());
        Ok(item)
    }
}

/// `Ok(None)`: there is no operator item, so it is the first start.
pub fn read_home(
    op: &OpClient,
    store: &dyn Store,
    waiting: impl FnMut(Duration),
) -> Result<Option<(Home, Item)>> {
    let Some(item) = op.operator_item(waiting)? else {
        return Ok(None);
    };
    let home = Home::read(store, op.vault())?;
    Ok(Some((home, item)))
}
