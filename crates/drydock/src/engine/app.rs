//! `AddApp`, `SwitchApp` and `RemoveApp`. An add plans the app's entry in the server's record, its
//! login key pair, the addresses OpenTofu makes for it (the approval of a Service is a footnote of
//! its row), what the server's program says it would change and, for a private name, the wait for
//! its Service; a remove plans the addresses OpenTofu takes down and the connector's stop, the
//! server's part and, with `purge`, the app's home, its folder on the volume and its key item. The
//! run (`run.rs`, `remove.rs`) keeps an order in which a crash leaves nothing pointing at nothing:
//! an add writes the entry without its key, then the key item (made once, read on every rerun),
//! then the entry with the key, then the addresses (one OpenTofu apply, its state stored), then
//! asks the server, then waits for the Service; a remove takes the addresses down, asks the
//! server, purges, takes the entry out, then deletes the key item. A switch gives an app that stays
//! other addresses; it and a remove change them in the order `switch.rs` keeps. All three change
//! the record's `apps`, the server and the app's own addresses, never the machine: OpenTofu runs
//! over the apps' addresses only, and a plan that reaches the machine is refused.

mod address;
mod key;
mod remove;
pub(super) mod rows;
pub(super) mod run;
mod switch;

use std::collections::{BTreeMap, BTreeSet};

use drydock_core::error::{Error, Result};
use drydock_core::paths::{PORT_MAX, PORT_MIN};
use drydock_core::request::{Outcome, WireToken};
use drydock_core::types::{AppName, Port, ServerName, ServiceLabel, ServiceName, name_of_service};

use self::switch::records_that_go;
use super::destroy::{address_rows, any_public, connector_row};
use super::move_volume::refuse_in_a_move;
use super::plan::Plan;
use super::{Action, Engine, Prepared, ServiceAt, secrets};
use crate::model::{App, AppService, ServerFile};
use crate::op::OpClient;
use crate::remote::{Planned, Remote};
use crate::ssh::Login;
use crate::tofu::address::Resource;
use crate::tofu::{Summary, Tofu};
use crate::workdir::Lock;
use rows::{
    Built, add_the_secrets, app_plan, describe, note_the_data_folder, note_what_stays_down,
    note_who_can_reach_it, request_for,
};

// What a person asked of one app.
struct Job<'a> {
    server: &'a ServerName,
    app: &'a AppName,
    change: Change,
    // The addresses the action is about: `None` the app's own, and the services by their names. It
    // leaves every other as it finds it.
    named: BTreeSet<Option<ServiceLabel>>,
}

enum Change {
    // The entry the add wants, as the record must hold it besides the key and the secrets.
    Add(App),
    // The record's entry with the addresses the switch wants.
    Switch(App),
    Remove { purge: bool },
}

impl<'a> Job<'a> {
    fn wanted(&self) -> Option<&App> {
        match &self.change {
            Change::Add(wanted) | Change::Switch(wanted) => Some(wanted),
            Change::Remove { .. } => None,
        }
    }

    fn names(&self, service: Option<&ServiceLabel>) -> bool {
        self.named.contains(&service.cloned())
    }

    // Whether an address the action is about is public, which takes a tunnel. Another public one of
    // the app may be down and stay so (`leave_others_down`), with no tunnel there.
    fn needs_the_tunnel(&self) -> bool {
        (self.wanted().into_iter().flat_map(App::addresses))
            .any(|it| it.public.is_some() && self.names(it.service))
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
                    (None, None) => free_port(server, ports_of(&record.apps)).ok_or_else(|| {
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
                        // An add names none, and leaves those that are there.
                        services: (record.apps.get(app))
                            .map(|held| held.services.clone())
                            .unwrap_or_default(),
                        secrets: BTreeSet::new(),
                        environment: None,
                        login_key: None,
                    }),
                    named: BTreeSet::from([None]),
                })
            }
            Action::SwitchApp {
                server,
                app,
                own,
                services,
            } => {
                let held = (record.apps.get(app)).ok_or_else(|| not_there(server, app))?;
                let mut wanted = held.clone();
                if let Some(own) = own {
                    let name = match &held.private {
                        Some(name) => name.clone(),
                        None => ServiceName::try_from(app.as_str().to_owned())
                            .map_err(Error::failure)?,
                    };
                    wanted.private = own.private.then_some(name);
                    wanted.public.clone_from(&own.public);
                }
                // A removal of a service that is not there is refused, unless the action is about
                // more: the run that took it away can have been cut after that.
                if own.is_none()
                    && let Some((label, None)) = services.first_key_value()
                    && services.len() == 1
                    && !held.services.contains_key(label)
                {
                    return Err(Error::failure(format!(
                        "{app} has no service {label} on {server}"
                    )));
                }
                wanted.services = services_after(server, app, record, held, services)?;
                let named = services.keys().cloned().map(Some);
                Ok(Job {
                    server,
                    app,
                    change: Change::Switch(wanted),
                    named: named.chain(own.iter().map(|_| None)).collect(),
                })
            }
            Action::RemoveApp { server, app, purge } => Ok(Job {
                server,
                app,
                change: Change::Remove { purge: *purge },
                named: BTreeSet::new(),
            }),
            Action::New { .. }
            | Action::Destroy { .. }
            | Action::Update { .. }
            | Action::Restart { .. }
            | Action::Toolchain { .. }
            | Action::Secrets { .. } => {
                unreachable!("only the app actions come here")
            }
        }
    }
}

fn ports_of(apps: &BTreeMap<AppName, App>) -> impl Iterator<Item = Port> {
    (apps.values().flat_map(App::addresses)).map(|it| it.port)
}

// The services of `app` with what a person wants of some of them.
fn services_after(
    server: &ServerName,
    app: &AppName,
    record: &ServerFile,
    held: &App,
    changes: &BTreeMap<ServiceLabel, Option<ServiceAt>>,
) -> Result<BTreeMap<ServiceLabel, AppService>> {
    let mut services = held.services.clone();
    let mut taken: BTreeSet<Port> = ports_of(&record.apps).collect();
    taken.extend((changes.values().flatten()).filter_map(|change| change.port));
    for (label, change) in changes {
        let Some(change) = change else {
            services.remove(label);
            continue;
        };
        let name = name_of_service(app, label).map_err(Error::failure)?;
        if !change.at.private && change.at.public.is_none() {
            return Err(Error::failure(format!(
                "service {label} of {app} needs an address: leave private or public on, or remove the service"
            )));
        }
        let port = match (held.services.get(label), change.port) {
            (Some(held), Some(port)) if held.port != port => {
                return Err(Error::failure(format!(
                    "service {label} of {app} has port {}: its port changes only when you remove it first",
                    held.port
                )));
            }
            (Some(held), _) => held.port,
            (None, Some(port)) => port,
            (None, None) => free_port(server, taken.iter().copied()).ok_or_else(|| {
                Error::failure(format!(
                    "{server} has no free port for service {label} of {app}"
                ))
            })?,
        };
        taken.insert(port);
        let service = AppService {
            port,
            private: change.at.private.then_some(name),
            public: change.at.public.clone(),
        };
        services.insert(label.clone(), service);
    }
    Ok(services)
}

fn not_there(server: &ServerName, app: &AppName) -> Error {
    Error::failure(format!("{app} is not on {server}"))
}

// The addresses of `app` as the commands take them, each after a space.
fn address_flags(job: &Job, app: &App) -> String {
    let mut flags = String::new();
    if app.private.is_some() {
        flags.push_str(" --private");
    }
    if let Some(host) = &app.public {
        let domain = host.as_str().strip_prefix(&format!("{}.", job.app));
        flags.push_str(&format!(" --public {}", domain.unwrap_or(host.as_str())));
    }
    flags
}

// What to run for an app whose add was cut before it had a login key: nothing else goes on first.
fn finish_the_add(job: &Job, entry: &App) -> String {
    format!(
        "its add has not ended: run it again first, drydock app add {} {} --port {}{}",
        job.server,
        job.app,
        entry.port,
        address_flags(job, entry)
    )
}

// Why an add of an app the record holds with another port or other addresses is refused, and what
// makes it so.
fn held_otherwise(job: &Job, entry: &App, wanted: &App) -> Error {
    let way = if entry.port != wanted.port {
        "its port changes only when you remove it first".to_owned()
    } else if entry.login_key.is_none() {
        finish_the_add(job, entry)
    } else {
        let flags = match address_flags(job, wanted) {
            none if none.is_empty() => " with --private, --public <domain> or both".to_owned(),
            flags => flags,
        };
        format!(
            "to change its addresses, press a on its page, or run drydock app address {} {}{flags}",
            job.server, job.app
        )
    };
    Error::failure(format!(
        "{} already exists on {} ({}): {way}",
        job.app,
        job.server,
        describe(entry)
    ))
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

impl<'a> Engine<'a> {
    pub(super) fn plan_app(&self, lock: &Lock, p: &Prepared, action: &Action) -> Result<Plan> {
        let job = Job::of(action, &p.record)?;
        if let Some(left) = self.leftovers(p, &job)? {
            return Ok(left);
        }
        self.build_app(lock, p, &job, false)
            .map(|(_, _, built)| built.plan)
    }

    // The client the items of an app are made, read and deleted through.
    pub(super) fn op_for_apps(&self) -> Result<&'a OpClient> {
        self.op.ok_or_else(|| {
            Error::failure("this action needs 1Password: the engine was given no op client")
        })
    }

    // The plan and what it was made from, with the login every call to the server of the action
    // goes over (its key is in the agent for `app_window`) and the OpenTofu that made the address
    // rows, whose plan is kept to apply when `save`.
    fn build_app(
        &self,
        lock: &Lock,
        p: &Prepared,
        job: &Job,
        save: bool,
    ) -> Result<(Login<'a>, Tofu<'a>, Built)> {
        let record = &p.record;
        match &job.change {
            Change::Add(wanted) => {
                self.op_for_apps()?;
                if let Some(entry) = record.apps.get(job.app)
                    && (entry.port, &entry.private, &entry.public)
                        != (wanted.port, &wanted.private, &wanted.public)
                {
                    return Err(held_otherwise(job, entry, wanted));
                }
            }
            Change::Switch(wanted) => {
                self.op_for_apps()?;
                if wanted.private.is_none() && wanted.public.is_none() {
                    return Err(Error::failure(format!(
                        "{} needs an address: leave private or public on, or remove the app",
                        job.app
                    )));
                }
                if wanted.login_key.is_none() {
                    return Err(Error::failure(format!(
                        "{} cannot change its addresses yet: {}",
                        job.app,
                        finish_the_add(job, &record.apps[job.app])
                    )));
                }
            }
            Change::Remove { purge } => {
                if *purge {
                    self.op_for_apps()?;
                }
                if !record.apps.contains_key(job.app) {
                    return Err(not_there(job.server, job.app));
                }
            }
        }
        let storage = p.storage.clone();
        let mut request = request_for(record, job, true, storage.clone())?;
        // The apps as the action leaves them, which OpenTofu is given.
        let mut after = record.clone();
        match job.wanted() {
            Some(wanted) => {
                after.apps.insert(job.app.clone(), wanted.clone());
                // The record refuses an entry it cannot hold when the add writes it; the plan says so first.
                after.check()?;
            }
            None => {
                after.apps.remove(job.app);
            }
        }
        let (tofu, changes, left_down) = self.check_addresses(lock, p, job, &after.apps, save)?;
        // The token the state holds already, which the server is asked with; when there is none,
        // an add's apply makes it, and a remove carries none.
        let token = match any_public(&after.apps) {
            true => tofu.run_token()?.as_ref().map(WireToken::from_secret),
            false => None,
        }
        .transpose()?;
        request.tunnel_token.clone_from(&token);
        let connector = (!matches!(job.change, Change::Add(_)))
            .then(|| connector_row(&changes))
            .flatten();
        let goes = records_that_go(record.apps.get(job.app), job.wanted());
        let goes_first: Vec<String> = (changes.resources.iter())
            .filter(|resource| goes.contains(&resource.addr))
            .map(|resource| resource.addr.clone())
            .collect();
        // The host goes down before the connector stops, which is a row of its own then.
        let (down, rest): (Vec<Resource>, Vec<Resource>) = (changes.resources.iter().cloned())
            .partition(|resource| connector.is_some() && goes_first.contains(&resource.addr));
        let address = address_rows(job.server, &Summary::of(rest), &after.apps);
        let mut before = address_rows(job.server, &Summary::of(down), &after.apps);
        before.extend(connector);
        let host = format!("{}.{}", job.server, p.settings.tailnet);
        let login = Login::start(
            self.runner,
            self.item.field("admin key")?,
            &host,
            record.host_key.as_ref(),
            self.app_window,
        )?;
        let remote = Remote::new(&login);
        refuse_in_a_move(&remote, p.storage.as_ref(), p.beside.as_ref())?;
        let planned = remote.plan(&request)?;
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
        let needs_tokens = secrets::lacks_a_token(&request, &planned);
        let mut built = app_plan(job, record, vault, planned, before, address, token);
        built.goes_first = goes_first;
        built.needs_tokens = needs_tokens;
        add_the_secrets(&mut built, job, record, p.kept_tokens.contains(job.app));
        note_the_data_folder(&mut built, job, storage.as_ref());
        let has_one = |record: &ServerFile| record.apps.values().any(|a| !a.services.is_empty());
        let first_service = job
            .wanted()
            .is_some_and(|wanted| !wanted.services.is_empty())
            && !(p.others.values().chain([record])).any(has_one);
        let tailnet = p.settings.tailnet.as_str();
        note_who_can_reach_it(&mut built, job, record, tailnet, first_service);
        note_what_stays_down(&mut built, left_down);
        built.changes = changes;
        Ok((login, tofu, built))
    }
}
