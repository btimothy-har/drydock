//! Home's rows from the store, and the one thing the unlock worker does: read the operator item,
//! then what the store holds.

use std::fmt::Display;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use drydock_core::error::Result;
use drydock_core::process::Runner;

use crate::cloudflare::{self, Zones};
use crate::engine::toolchain::{applied, words};
use crate::model::App;
use crate::op::{Item, OpClient};
use crate::store::{Snapshot, Store, Want};
use crate::vendor::Vendors;

use super::{AppRow, Cloudflare, Home, ServerRow, VolumeRow};

impl Cloudflare {
    /// What Cloudflare says of the token the item holds: one `op` call, then the domains from
    /// `zones`, or from Cloudflare itself when `fresh`. A read that fails is an answer too: the
    /// Cloudflare page and the add form say why the item cannot be used or gave no domains.
    pub fn read(runner: &Runner, op: &OpClient, zones: &Zones, fresh: bool) -> Cloudflare {
        let token = match cloudflare::read(op) {
            Ok(Some(token)) => token,
            Ok(None) => return Cloudflare::NotSet,
            Err(error) => return Cloudflare::Unreadable(error.message),
        };
        let vendors = Vendors::new(runner);
        let asked = if fresh {
            zones.fresh(&vendors, &token)
        } else {
            zones.get(&vendors, &token)
        };
        match asked {
            Ok(found) => Cloudflare::Domains(found.domains),
            Err(error) => Cloudflare::Refused(error.message),
        }
    }
}

// What the store alone can say about a server or an app: its state is not checked live.
const NOT_CHECKED: &str = "not checked";

impl Home {
    /// The servers and volumes of `snapshot`, with `vault` saying where they were read from.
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
                    profiles: words(applied(record).iter().map(|p| p.as_str())),
                    state: NOT_CHECKED.to_owned(),
                    apps: record
                        .apps
                        .iter()
                        .map(|(app, details)| app_row(app, details, tailnet))
                        .collect(),
                    region: record.region.to_string(),
                    size: record.size.to_string(),
                    packages: words(record.packages.iter().map(|p| p.as_str())),
                    host_key: record.host_key.clone(),
                }
            })
            .collect();
        let volumes = snapshot
            .volumes
            .iter()
            .map(|(name, row)| VolumeRow {
                name: name.to_string(),
                region: row.record.region.to_string(),
                size_gb: row.record.size_gb,
                kind: row.record.kind,
                // As `storage list` says it: a volume with no instance is free, whatever server
                // name its record kept.
                server: match (&row.record.server, &row.record.instance) {
                    (Some(server), Some(_)) => Some(server.to_string()),
                    (None, Some(instance)) => Some(format!("instance {instance}")),
                    (_, None) => None,
                },
            })
            .collect();
        Home {
            vault: vault.to_owned(),
            servers,
            volumes,
            note: None,
            defaults: snapshot
                .settings
                .as_ref()
                .map(|settings| settings.defaults.clone()),
            tailnet: tailnet.cloned(),
            cloudflare_item: snapshot.cloudflare_item,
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
