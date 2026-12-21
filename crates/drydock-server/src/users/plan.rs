//! What the users phase would change: one list of changes from what is on the server and what
//! is wanted, each of which becomes a step or a note of the report.

use std::collections::{BTreeMap, BTreeSet};

use super::super::accounts::{APP_UID_MAX, Accounts};
use super::super::journal::Journal;
use super::super::tools;
use super::super::{Ctx, Report, wanted_route};
use super::{key_text, sshd_text, tmpfiles_line, user};
use drydock_core::error::{Error, Result};
use drydock_core::files;
use drydock_core::paths::APP_UID_BASE;
use drydock_core::request::{Did, Request, RequestApp};
use drydock_core::state::{PrivateRoute, State, StateApp};
use drydock_core::types::{AppName, CommitSha, ItemTitle, ServiceName, Uid, VaultName};

const STAGED_COMMIT: &str = "COMMIT";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Verb {
    Create,
    Adopt,
    Restore,
    Update,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) secrets_item: Option<ItemTitle>,
    pub(super) private: Vec<PrivateRoute>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Change {
    Tools,
    NoApparmor,
    Sshd,
    Vault(VaultName),
    Retire(AppName, Uid),
    Unknown(String),
    App {
        verb: Verb,
        app: AppName,
        uid: Uid,
        entry: Entry,
    },
    Key(AppName),
    SecretsFolder(AppName),
    Commit,
}

impl Change {
    /// Puts what the change is on the report: a step, or a note for what is left alone.
    pub(super) fn record(&self, report: &mut Report) {
        match self {
            Change::Tools => report.step("tools", Did::Changed),
            Change::NoApparmor => report
                .note("no AppArmor here (no /etc/apparmor.d), so no profile for podman is written"),
            Change::Sshd => report.step("sshd", Did::Changed),
            Change::Vault(_) => report.step("vault", Did::Changed),
            Change::Retire(app, uid) => {
                report.step_for("user", Some(app), Did::Removed, Some(*uid));
            }
            Change::Unknown(app) => report.note(format!(
                "unknown {}: an account drydock has no record of; left alone",
                user(app)
            )),
            Change::App { verb, app, uid, .. } => {
                let did = if *verb == Verb::Create {
                    Did::Created
                } else {
                    Did::Changed
                };
                report.step_for("user", Some(app), did, Some(*uid));
            }
            Change::Key(app) => report.step_for("key", Some(app), Did::Changed, None),
            Change::SecretsFolder(app) => {
                report.step_for("secrets-folder", Some(app), Did::Changed, None);
            }
            Change::Commit => {}
        }
    }
}

/// Everything a run looks at before it decides.
pub(super) struct Observed<'a> {
    pub(super) request: &'a Request,
    pub(super) state: Option<State>,
    pub(super) accounts: Accounts,
    pub(super) commit: CommitSha,
    tools_due: bool,
    apparmor: bool,
    sshd_current: bool,
    keys_current: BTreeSet<AppName>,
    folders_listed: BTreeSet<AppName>,
    held_back: BTreeSet<ServiceName>,
}

pub(super) fn zero_commit() -> CommitSha {
    CommitSha::try_from("0".repeat(40)).expect("forty zeros are a commit")
}

fn staged_commit(ctx: &Ctx) -> Result<CommitSha> {
    let path = ctx.stage.join(STAGED_COMMIT);
    match files::read_optional(&path)? {
        None => Ok(zero_commit()),
        Some(text) => CommitSha::try_from(text.trim().to_owned())
            .map_err(|e| Error::failure(format!("{}: {e}", path.display()))),
    }
}

pub(super) fn observe<'a>(ctx: &Ctx<'a>) -> Result<Observed<'a>> {
    let paths = ctx.paths;
    let request = ctx.request;
    let state = State::load(&paths.state_file())?;
    let commit = staged_commit(ctx)?;
    let built_from = state
        .as_ref()
        .map_or_else(zero_commit, |s| s.drydock_commit.clone());
    let sshd = files::read_optional(&paths.sshd_dropin())?;
    let tmpfiles = files::read_optional(&paths.tmpfiles())?.unwrap_or_default();
    let listed: BTreeSet<&str> = tmpfiles.lines().collect();
    let mut keys_current = BTreeSet::new();
    let mut folders_listed = BTreeSet::new();
    for (app, wanted) in &request.apps {
        let key_file = paths.keys_dir().join(user(app.as_str()));
        if files::read_optional(&key_file)?.as_deref()
            == Some(key_text(wanted.login_key.as_str()).as_str())
        {
            keys_current.insert(app.clone());
        }
        if listed.contains(tmpfiles_line(app.as_str()).as_str()) {
            folders_listed.insert(app.clone());
        }
    }
    let sshd_wanted = Some(sshd_text());
    Ok(Observed {
        tools_due: tools::due(paths, &built_from, &commit),
        apparmor: tools::has_apparmor(paths),
        sshd_current: sshd == sshd_wanted
            && !Journal::new(paths.journal())
                .open_steps()?
                .contains("sshd-reload"),
        accounts: Accounts::load(&paths.passwd())?,
        request,
        state,
        commit,
        keys_current,
        folders_listed,
        held_back: ctx.held_back.borrow().clone(),
    })
}

/// The private routes of an app as the state keeps it: the wanted one if it was not set by
/// hand, then any the state has that the request lacks. Only the services phase removes a
/// route, after its Service is gone, so this phase never forgets one.
fn private_for(
    wanted: &RequestApp,
    recorded: Option<&StateApp>,
    held_back: &BTreeSet<ServiceName>,
) -> Vec<PrivateRoute> {
    let mut routes: Vec<PrivateRoute> = wanted_route(wanted)
        .into_iter()
        .filter(|route| !held_back.contains(&route.name))
        .collect();
    for route in recorded.map_or(&[][..], |r| &r.private[..]) {
        if !routes.iter().any(|r| r.name == route.name) {
            routes.push(route.clone());
        }
    }
    routes
}

/// Refuses what no change could make right, before the first change.
fn check_accounts(seen: &Observed, apps: &BTreeMap<AppName, StateApp>) -> Result<()> {
    for app in seen.request.apps.keys() {
        let name = user(app.as_str());
        let have = seen.accounts.uid_of(&name);
        let recorded = apps.get(app).map(|a| u32::from(a.uid));
        match (have, recorded) {
            (None, Some(id)) => {
                if let Some(holder) = seen.accounts.holder_of(id) {
                    return Err(Error::failure(format!(
                        "{name}'s recorded id {id} is used by {holder}"
                    )));
                }
            }
            (Some(have), recorded)
                if !(APP_UID_BASE..=APP_UID_MAX).contains(&have)
                    || recorded.is_some_and(|id| id != have) =>
            {
                return Err(Error::failure(format!(
                    "{name} has uid {have}, expected {APP_UID_BASE}-{APP_UID_MAX} and the state's id"
                )));
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn changes(seen: &Observed) -> Result<Vec<Change>> {
    let no_apps = BTreeMap::new();
    let apps = seen.state.as_ref().map_or(&no_apps, |s| &s.apps);
    check_accounts(seen, apps)?;
    let request = seen.request;
    let mut list = Vec::new();
    if seen.tools_due {
        list.push(Change::Tools);
        if !seen.apparmor {
            list.push(Change::NoApparmor);
        }
    }
    if !seen.sshd_current {
        list.push(Change::Sshd);
    }
    let state_vault = seen.state.as_ref().and_then(|s| s.vault.as_ref());
    if let Some(vault) = request.vault.as_ref().filter(|v| state_vault != Some(*v)) {
        list.push(Change::Vault(vault.clone()));
    }
    for (app, recorded) in apps {
        if !recorded.retired && !request.apps.contains_key(app) {
            list.push(Change::Retire(app.clone(), recorded.uid));
        }
    }
    for suffix in seen.accounts.app_names() {
        if !apps.contains_key(suffix) && !request.apps.contains_key(suffix) {
            list.push(Change::Unknown(suffix.to_owned()));
        }
    }
    // Above every id in the state and the password file, so a crash between useradd and the
    // state write cannot hand an id out twice, and a retired app's id is never given away.
    let mut top = apps
        .values()
        .map(|a| u32::from(a.uid))
        .chain(seen.accounts.app_range_ids())
        .fold(APP_UID_BASE - 1, u32::max);
    for (app, wanted) in &request.apps {
        let recorded = apps.get(app);
        let entry = Entry {
            secrets_item: wanted.secrets_item.clone(),
            private: private_for(wanted, recorded, &seen.held_back),
        };
        let have = seen.accounts.uid_of(&user(app.as_str()));
        let (verb, id) = match (have, recorded) {
            (None, Some(r)) => (Some(Verb::Create), u32::from(r.uid)),
            (None, None) => {
                top += 1;
                (Some(Verb::Create), top)
            }
            (Some(have), None) => (Some(Verb::Adopt), have),
            (Some(have), Some(r)) if r.retired => (Some(Verb::Restore), have),
            (Some(have), Some(r)) => {
                let same = r.secrets_item == entry.secrets_item && r.private == entry.private;
                ((!same).then_some(Verb::Update), have)
            }
        };
        if let Some(verb) = verb {
            let uid = Uid::try_from(id).map_err(Error::failure)?;
            list.push(Change::App {
                verb,
                app: app.clone(),
                uid,
                entry,
            });
        }
        if !seen.keys_current.contains(app) {
            list.push(Change::Key(app.clone()));
        }
        if wanted.secrets_item.is_some() && !seen.folders_listed.contains(app) {
            list.push(Change::SecretsFolder(app.clone()));
        }
    }
    let built_from = seen
        .state
        .as_ref()
        .map_or_else(zero_commit, |s| s.drydock_commit.clone());
    if built_from != seen.commit {
        list.push(Change::Commit);
    }
    Ok(list)
}

pub fn plan(ctx: &Ctx, report: &mut Report) -> Result<()> {
    changes(&observe(ctx)?)?
        .iter()
        .for_each(|change| change.record(report));
    Ok(())
}
