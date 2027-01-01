//! An app's secrets, which live in a 1Password Environment of its own. The record holds the
//! Environment's id, drydock's vault keeps the token of the service account that reads it, and the
//! server is given that token and reads the Environment itself: no value ever reaches this Mac.
//!
//! The app's page chooses the Environment (`choose_environment`) and keeps the token
//! (`keep_token`), each one write to 1Password. `Secrets`, the action of the page and of `drydock
//! app secrets`, brings the server up to what 1Password holds and has it read again.

use std::collections::BTreeMap;

use drydock_core::error::{Error, Result};
use drydock_core::process::Secret;
use drydock_core::request::{Did, Request, WireToken};
use drydock_core::types::{AppName, EnvironmentId, ServerName};

use super::app::run::{Course, refuse_unless_shown};
use super::event::{Ending, Event};
use super::move_volume::refuse_in_a_move;
use super::plan::{Account, Plan, Verb};
use super::toolchain::row;
use super::{Action, Engine, Prepared};
use crate::model::{App, ServerFile};
use crate::op::OpClient;
use crate::op::environments::environment_name;
use crate::op::server::KeptToken;
use crate::remote::{Planned, Remote};
use crate::server_request::request_of;
use crate::ssh::Login;
use crate::store::Write;
use crate::workdir::Lock;

/// The Environment an app is given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnvironmentChoice {
    /// The one drydock names after the server and the app: found by its name, else made.
    Own,
    Existing(EnvironmentId),
}

const OPEN_THE_PAGE: &str =
    "run drydock, press Enter on the app's row of the Cloud tab, and set its secrets up there";

/// Whether an app of the request has an Environment.
pub(super) fn holds_an_environment(request: &Request) -> bool {
    request.apps.values().any(|app| app.environment.is_some())
}

/// Whether the server says that it lacks the token of an app's Environment. One whose program is
/// still to be installed says nothing, and may lack any.
pub(super) fn lacks_a_token(request: &Request, planned: &Planned) -> bool {
    holds_an_environment(request)
        && match planned {
            Planned::NotInstalled => true,
            Planned::Steps(outcome) => (outcome.steps.iter())
                .any(|done| done.step.as_str() == "app-token" && done.did == Did::Created),
        }
}

// Puts each kept token in the request that was kept for the Environment the app has there.
fn add_tokens(request: &mut Request, kept: &BTreeMap<AppName, KeptToken>) -> Result<()> {
    for (name, app) in &mut request.apps {
        if let Some(kept) = kept.get(name)
            && app.environment.as_ref() == Some(&kept.environment)
        {
            app.environment_token = Some(WireToken::from_secret(&kept.token)?);
        }
    }
    Ok(())
}

pub(super) struct SecretsPlan<'a> {
    pub(super) plan: Plan,
    login: Login<'a>,
    request: Request,
    // The record with the Environment of the kept token, for an app whose entry has none.
    adopted: Option<ServerFile>,
}

impl<'a> Engine<'a> {
    pub(super) fn add_kept_tokens(&self, server: &ServerName, request: &mut Request) -> Result<()> {
        add_tokens(request, &self.op_for_apps()?.kept_tokens(server)?)
    }

    /// Gives the app its Environment, making the one of its own when there is none of that name
    /// yet, and records its id. The server is not told: that is `Secrets`, once a token is kept.
    pub fn choose_environment(
        &self,
        server: &ServerName,
        app: &AppName,
        choice: &EnvironmentChoice,
    ) -> Result<EnvironmentId> {
        let lock = self.workdir.lock()?;
        let (p, entry) = self.settled(&lock, server, app)?;
        let id = match choice {
            EnvironmentChoice::Existing(id) => id.clone(),
            EnvironmentChoice::Own => self.own_environment(server, app)?,
        };
        if entry.environment.as_ref() != Some(&id) {
            self.store.write(Write {
                server: server.clone(),
                record: with_environment(&p.record, app, &id),
                state: None,
            })?;
        }
        Ok(id)
    }

    /// Keeps the token of the service account that reads the app's Environment, in place of the
    /// one kept before.
    pub fn keep_token(&self, server: &ServerName, app: &AppName, token: Secret) -> Result<()> {
        let lock = self.workdir.lock()?;
        let (_, entry) = self.settled(&lock, server, app)?;
        let environment = entry.environment.ok_or_else(|| no_environment(app))?;
        let kept = KeptToken { environment, token };
        self.op_for_apps()?.keep_token(server, app, &kept)
    }

    /// What a destroy leaves of its apps' secrets, and what a person deletes when the server does
    /// not come back; none when no app has an Environment or a kept token.
    pub(super) fn secrets_left(&self, p: &Prepared, server: &ServerName) -> Option<String> {
        let mut apps = p.kept_tokens.clone();
        apps.extend(
            (p.record.apps.iter())
                .filter(|(_, app)| app.environment.is_some())
                .map(|(name, _)| name.clone()),
        );
        let names: Vec<&str> = apps.iter().map(AppName::as_str).collect();
        let vault = self.op.map_or("drydock", OpClient::vault);
        (!names.is_empty()).then(|| {
            format!(
                "Kept in 1Password for {}: the Environments, the service accounts and the tokens drydock keeps of them, so that a server {server} made again can have the secrets back. If it does not come back, delete the service accounts on 1password.com, then the Environments and the items \"service account {server} <app>\" in vault {vault}",
                names.join(", ")
            )
        })
    }

    // The store's record once what a killed run left in the server's folder is stored, for a
    // record written before that would be lost to the folder's; and the app's entry.
    fn settled<'l>(
        &self,
        lock: &'l Lock,
        server: &ServerName,
        app: &AppName,
    ) -> Result<(Prepared<'l>, App)> {
        let action = Action::Secrets {
            server: server.clone(),
            app: app.clone(),
        };
        let mut p = self.prepare(lock, &action)?;
        if p.left.is_some() {
            self.store_folder(&mut p, server)?;
        }
        let entry = entry_of(&p.record, server, app)?.clone();
        Ok((p, entry))
    }

    fn own_environment(&self, server: &ServerName, app: &AppName) -> Result<EnvironmentId> {
        let op = self.op_for_apps()?;
        let name = environment_name(server, app);
        let mut found = op.environments()?;
        found.retain(|environment| environment.name == name);
        match found.as_slice() {
            [] => op.create_environment(&name),
            [one] => Ok(one.id.clone()),
            several => {
                let ids: Vec<&str> = several.iter().map(|e| e.id.as_str()).collect();
                Err(Error::failure(format!(
                    "1Password holds {} Environments named \"{name}\" ({}): choose the right one from the list, or rename the others in 1Password",
                    ids.len(),
                    ids.join(", ")
                )))
            }
        }
    }

    /// The plan, with what its run goes on with. The kept token is read here, so that a server
    /// that holds another one is found; an app without an Environment takes the one of its kept
    /// token, which is how a server made again gets its secrets back.
    pub(super) fn secrets_plan(
        &self,
        p: &Prepared,
        server: &ServerName,
        app: &AppName,
    ) -> Result<SecretsPlan<'a>> {
        let entry = entry_of(&p.record, server, app)?;
        if entry.login_key.is_none() {
            return Err(Error::failure(format!(
                "{app} is not finished on {server}: run the same drydock app add again, then this"
            )));
        }
        let kept = self.op_for_apps()?.kept_tokens(server)?;
        let adopted = match (&entry.environment, kept.get(app)) {
            (None, None) => return Err(no_environment(app)),
            (None, Some(kept)) => Some(with_environment(&p.record, app, &kept.environment)),
            (Some(id), Some(kept)) if kept.environment == *id => None,
            (Some(_), _) => {
                return Err(Error::failure(format!(
                    "{app} needs a token for its 1Password Environment: {OPEN_THE_PAGE}"
                )));
            }
        };
        let mut steps = Vec::new();
        if adopted.is_some() {
            steps.push(row(
                Account::OnePassword,
                Verb::Record,
                format!("environment: {app}"),
            ));
        }
        let mut request = request_of(adopted.as_ref().unwrap_or(&p.record), p.storage.clone());
        add_tokens(&mut request, &kept)?;
        let login = self.admin_login(p, server)?;
        let remote = Remote::new(&login);
        refuse_in_a_move(&remote, p.storage.as_ref(), p.beside.as_ref())?;
        let changes = match remote.plan(&request)? {
            Planned::NotInstalled => true,
            Planned::Steps(outcome) => {
                if let Some(failed) = outcome.failed {
                    return Err(Error::failure(format!(
                        "the server could not plan the change: {}",
                        failed.message
                    )));
                }
                outcome.steps.iter().any(|done| done.did != Did::Unchanged)
            }
        };
        if changes {
            steps.push(row(Account::Server, Verb::Change, format!("app: {app}")));
        }
        steps.push(row(Account::Server, Verb::Write, format!("secrets: {app}")));
        Ok(SecretsPlan {
            plan: Plan {
                title: format!("Load the secrets of {app} on {server} from 1Password"),
                steps,
            },
            login,
            request,
            adopted,
        })
    }

    pub(super) fn run_secrets(
        &self,
        action: &Action,
        server: &ServerName,
        app: &AppName,
        shown: &Plan,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> Result<Ending> {
        emit(Event::Preparing);
        let lock = self.workdir.lock()?;
        let p = self.prepare(&lock, action)?;
        let made = self.secrets_plan(&p, server, app)?;
        refuse_unless_shown(&p, Some(&made.plan), shown)?;
        let remote = Remote::new(&made.login);
        let mut c = Course::new(emit, stop);
        // `asked` also ends the run once a step failed.
        for (at, step) in made.plan.steps.iter().enumerate() {
            if !c.asked() {
                break;
            }
            match step.verb {
                Verb::Record => {
                    c.step(at, || {
                        self.store.write(Write {
                            server: server.clone(),
                            record: made.adopted.clone().expect("the row is there for it"),
                            state: None,
                        })
                    });
                }
                Verb::Change => {
                    let mut outcome = None;
                    c.step(at, || {
                        let answer = outcome.insert(remote.apply(&made.request)?);
                        match &answer.failed {
                            Some(failed) => Err(Error::failure(failed.message.clone())),
                            None => Ok(()),
                        }
                    });
                    if let Some(outcome) = outcome {
                        c.tell_the_server(&outcome, server, at);
                    }
                }
                _ => {
                    let mut notes = Vec::new();
                    c.step(at, || {
                        notes = remote.read_secrets(app)?;
                        notes.push(loaded(app, &remote.secret_names(app)?));
                        Ok(())
                    });
                    for message in notes {
                        c.emit(Event::Note { message });
                    }
                }
            }
        }
        Ok(c.finish())
    }
}

/// What a purge leaves of the app's secrets.
pub(super) fn left_by_a_purge(app: &AppName) -> String {
    format!(
        "Kept: the 1Password Environment of {app} and its 1Password service account. If nothing else uses them, delete the service account on 1password.com, then the Environment in 1Password"
    )
}

fn entry_of<'r>(record: &'r ServerFile, server: &ServerName, app: &AppName) -> Result<&'r App> {
    (record.apps.get(app)).ok_or_else(|| Error::failure(format!("{app} is not on {server}")))
}

fn with_environment(record: &ServerFile, app: &AppName, id: &EnvironmentId) -> ServerFile {
    let mut record = record.clone();
    if let Some(entry) = record.apps.get_mut(app) {
        entry.environment = Some(id.clone());
    }
    record
}

fn no_environment(app: &AppName) -> Error {
    Error::failure(format!(
        "{app} has no 1Password Environment: {OPEN_THE_PAGE}"
    ))
}

// What a person is told once the server has read the Environment.
fn loaded(app: &AppName, names: &[String]) -> String {
    let has = match names {
        [] => "no secrets".to_owned(),
        [name] => format!("1 secret: {name}"),
        names => format!("{} secrets: {}", names.len(), names.join(", ")),
    };
    format!(
        "{app} now has {has}. Restart {app} if it is running: until then it keeps the old values"
    )
}
