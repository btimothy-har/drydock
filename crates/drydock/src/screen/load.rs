//! Home's rows from the store, and the one thing the unlock worker does: read the operator item,
//! then what the store holds.

use std::fmt::Display;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use drydock_core::error::Result;
use drydock_core::process::Runner;
use drydock_core::types::{AppName, EnvironmentId, Hostname, ServiceName};

use crate::cloudflare::{self, Zones};
use crate::model::App;
use crate::op::{Item, OpClient};
use crate::store::{Snapshot, Store, Want};
use crate::vendor::Vendors;

use super::{AppRow, Cloudflare, Home, ServerRow, ServiceRow, VolumeRow};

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
                    state: String::new(),
                    toolchain: None,
                    apps: record
                        .apps
                        .iter()
                        .map(|(app, details)| {
                            let kept = snapshot.kept_tokens.get(&(name.clone(), app.clone()));
                            let old_key =
                                (snapshot.login_notes).contains(&(name.clone(), app.clone()));
                            app_row(app, details, tailnet, kept, old_key)
                        })
                        .collect(),
                    region: record.region.to_string(),
                    size: record.size.to_string(),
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
                server: row.record.holder(),
                was_on: row.record.was_on().map(ToString::to_string),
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
            network: snapshot
                .settings
                .as_ref()
                .map(|settings| settings.vultr.network.to_string()),
            tailnet: tailnet.cloned(),
            cloudflare_item: snapshot.cloudflare_item,
        }
    }

    /// The Home of what the store holds, which is what `read_home` shows.
    pub fn read(store: &dyn Store, vault: &str) -> Result<Home> {
        Ok(Home::from_snapshot(&store.load(&Want::default())?, vault))
    }
}

fn app_row(
    name: &AppName,
    app: &App,
    tailnet: Option<&impl Display>,
    kept: Option<&EnvironmentId>,
    old_key: bool,
) -> AppRow {
    let shown = |private: &Option<ServiceName>, public: &Option<Hostname>| {
        let public = public.as_ref().map(ToString::to_string);
        let private = private.as_ref().map(|name| match tailnet {
            Some(tailnet) => format!("{name}.{tailnet}"),
            None => name.to_string(),
        });
        // Public is the wider exposure, so it is the one a list shows when there are both.
        let address = (public.as_ref().map(|host| format!("public   {host}")))
            .or(private.as_ref().map(|host| format!("private  {host}")))
            .unwrap_or_default();
        (address, private, public)
    };
    let services = (app.services.iter()).map(|(label, service)| {
        let (address, private, public) = shown(&service.private, &service.public);
        ServiceRow {
            name: label.clone(),
            address,
            private,
            public,
            port: service.port,
        }
    });
    let (address, private, public) = shown(&app.private, &app.public);
    AppRow {
        name: name.to_string(),
        address,
        private,
        public,
        port: app.port,
        services: services.collect(),
        environment: app.environment.clone(),
        token_for: kept.cloned(),
        old_key,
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
