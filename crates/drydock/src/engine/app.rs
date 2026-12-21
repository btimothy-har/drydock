//! `AddApp` and `RemoveApp`. An add plans the app's entry in the server's record, its login key
//! pair and what the server's program says it would change; a remove plans the server's part and,
//! with `purge`, the app's home and its key item. The run (`run.rs`, `remove.rs`) keeps an order
//! in which a crash leaves nothing pointing at nothing: an add writes the entry without its key,
//! then the key item (made once, read on every rerun), then the entry with the key, then asks the
//! server; a remove asks the server, purges, takes the entry out, then deletes the key item. An
//! app changes the record's `apps` and the server, never the machine: nothing here reads the
//! server's folder or runs OpenTofu.

mod key;
mod remove;
mod rows;
mod run;

use std::collections::BTreeSet;

use drydock_core::error::{Error, Result};
use drydock_core::paths::{PORT_MAX, PORT_MIN};
use drydock_core::request::Outcome;
use drydock_core::types::{AppName, Port, ServerName};

use super::plan::Plan;
use super::{Action, Engine, NO_SETTINGS};
use crate::model::{App, ServerFile, Settings};
use crate::op::OpClient;
use crate::remote::{Planned, Remote};
use crate::ssh::Login;
use crate::store::Want;
use crate::workdir::Lock;
use rows::{Built, app_plan, describe, request_for};

// What a person asked of one app.
struct Job<'a> {
    server: &'a ServerName,
    app: &'a AppName,
    change: Change,
}

enum Change {
    // The entry the add wants, as the record must hold it besides the key.
    Add(App),
    Remove { purge: bool },
}

impl<'a> Job<'a> {
    fn wanted(&self) -> Option<&App> {
        match &self.change {
            Change::Add(wanted) => Some(wanted),
            Change::Remove { .. } => None,
        }
    }

    fn purge(&self) -> bool {
        matches!(self.change, Change::Remove { purge: true })
    }

    // An add that names no port keeps the port of the entry the record already holds for the
    // app, so a rerun finds the entry it made, or else takes a free one.
    fn of(action: &'a Action, record: &ServerFile) -> Result<Job<'a>> {
        match action {
            Action::AddApp {
                server,
                app,
                port,
                private,
                public,
            } => {
                let port = match (port, record.apps.get(app)) {
                    (Some(port), _) => *port,
                    (None, Some(held)) => held.port,
                    (None, None) => free_port(server, record.apps.values().map(|a| a.port))
                        .ok_or_else(|| {
                            Error::failure(format!("{server} has no free port for {app}"))
                        })?,
                };
                Ok(Job {
                    server,
                    app,
                    change: Change::Add(App {
                        port,
                        private: private.clone(),
                        public: public.clone(),
                        secrets: BTreeSet::new(),
                        login_key: None,
                    }),
                })
            }
            Action::RemoveApp { server, app, purge } => Ok(Job {
                server,
                app,
                change: Change::Remove { purge: *purge },
            }),
            Action::New { .. } | Action::Destroy { .. } => {
                unreachable!("only the app actions come here")
            }
        }
    }
}

/// A port for a new app of `server`, none of `taken`: it starts from a place in the record's
/// range that the server's name fixes and goes up from there, so that a plan, the run after it
/// and any caller that shows the port beforehand choose alike, and two servers rarely start at
/// the same port. `None` when every port of the range is taken.
pub fn free_port(server: &ServerName, taken: impl IntoIterator<Item = Port>) -> Option<Port> {
    let taken: BTreeSet<Port> = taken.into_iter().collect();
    let span = PORT_MAX - PORT_MIN + 1;
    // FNV-1a: the same on every machine and release, which the standard hasher does not promise.
    let start = server.as_str().bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    }) % span;
    (0..span)
        .filter_map(|step| Port::try_from(PORT_MIN + (start + step) % span).ok())
        .find(|port| !taken.contains(port))
}

// What an app action starts from: the work folder's lock, held to its end, and what the store
// holds of the server.
struct Held {
    _lock: Lock,
    settings: Settings,
    record: ServerFile,
}

impl<'a> Engine<'a> {
    pub(super) fn plan_app(&self, action: &Action) -> Result<Plan> {
        let held = self.hold(action)?;
        let job = Job::of(action, &held.record)?;
        if let Some(left) = self.leftovers(&held, &job)? {
            return Ok(left);
        }
        self.build_app(&held, &job).map(|(_, built)| built.plan)
    }

    // The one place an app action takes the work folder's lock and reads the store.
    fn hold(&self, action: &Action) -> Result<Held> {
        let lock = self.workdir.lock()?;
        let server = action.name();
        let mut snapshot = self.store.load(&Want::default())?;
        let settings = snapshot
            .settings
            .ok_or_else(|| Error::failure(NO_SETTINGS))?;
        let record = snapshot
            .servers
            .remove(server)
            .map(|row| row.record)
            .filter(|record| record.host_key.is_some())
            .ok_or_else(|| {
                Error::failure(format!(
                    "{server} has no entry with a recorded host key: run drydock server new {server} first"
                ))
            })?;
        Ok(Held {
            _lock: lock,
            settings,
            record,
        })
    }

    // The client the login key items are made, read and deleted through.
    fn op_for_apps(&self) -> Result<&'a OpClient> {
        self.op.ok_or_else(|| {
            Error::failure("this action needs 1Password: the engine was given no op client")
        })
    }

    // The plan and what it was made from, with the login every call to the server of the action
    // goes over: its key is in the agent for `app_window`.
    fn build_app(&self, held: &Held, job: &Job) -> Result<(Login<'a>, Built)> {
        let record = &held.record;
        match &job.change {
            Change::Add(wanted) => {
                self.op_for_apps()?;
                if let Some(entry) = record.apps.get(job.app)
                    && (App {
                        login_key: None,
                        ..entry.clone()
                    }) != *wanted
                {
                    return Err(Error::failure(format!(
                        "{} already exists on {} ({}): remove it first",
                        job.app,
                        job.server,
                        describe(entry)
                    )));
                }
            }
            Change::Remove { purge } => {
                if *purge {
                    self.op_for_apps()?;
                }
                if !record.apps.contains_key(job.app) {
                    return Err(Error::failure(format!(
                        "{} is not on {}",
                        job.app, job.server
                    )));
                }
            }
        }
        let request = request_for(record, job, true)?;
        if let Some(wanted) = job.wanted() {
            // The record refuses an entry it cannot hold when the add writes it; the plan says so first.
            let mut after = record.clone();
            after.apps.insert(job.app.clone(), wanted.clone());
            after.check()?;
        }
        let host = format!("{}.{}", job.server, held.settings.tailnet);
        let login = Login::start(
            self.runner,
            self.item.field("admin key")?,
            &host,
            record.host_key.as_ref(),
            self.app_window,
        )?;
        let planned = Remote::new(&login).plan(&request)?;
        // A plan the server could not finish would show less than the change does.
        if let Planned::Steps(Outcome {
            failed: Some(failed),
            ..
        }) = &planned
        {
            return Err(Error::failure(format!(
                "the server could not plan the change: {}",
                failed.message
            )));
        }
        let vault = self.op.map(OpClient::vault);
        Ok((login, app_plan(job, record, vault, planned)))
    }
}
