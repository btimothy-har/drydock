//! What the users phase would change: one list of changes from what is on the server and what
//! is wanted, each of which becomes a step or a note of the report.

use std::collections::{BTreeMap, BTreeSet};

use super::super::accounts::{Accounts, SubIds, app_uid, sub_range};
use super::super::journal::Journal;
use super::super::tools;
use super::super::{Ctx, Report, wanted_routes};
use super::{MANAGER_RELOAD, key_text, manager_text, sshd_text, tmpfiles_line, tries_text, user};
use drydock_core::error::{Error, Result};
use drydock_core::files;
use drydock_core::paths::{APP_USER_PREFIX, SUBGID, SUBUID};
use drydock_core::request::{Did, Request, RequestApp};
use drydock_core::state::{PrivateRoute, State, StateApp};
use drydock_core::types::{AppName, CommitSha, EnvironmentId, ServiceName, Uid};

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
    pub(super) environment: Option<EnvironmentId>,
    pub(super) private: Vec<PrivateRoute>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Change {
    Tools,
    NoApparmor,
    Sshd,
    Retire(AppName, Uid),
    Unknown(String),
    App {
        verb: Verb,
        app: AppName,
        uid: Uid,
        entry: Entry,
    },
    Manager(AppName, Uid),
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
            Change::Manager(app, _) => {
                report.step_for("app-manager", Some(app), Did::Changed, None);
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
    groups: Accounts,
    pub(super) subuids: SubIds,
    pub(super) subgids: SubIds,
    pub(super) commit: CommitSha,
    tools_due: bool,
    apparmor: bool,
    sshd_current: bool,
    keys_current: BTreeSet<AppName>,
    managers_current: BTreeSet<AppName>,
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
    let tries = files::read_optional(&paths.sshd_tries_dropin())?;
    let tmpfiles = files::read_optional(&paths.tmpfiles())?.unwrap_or_default();
    let listed: BTreeSet<&str> = tmpfiles.lines().collect();
    let mut keys_current = BTreeSet::new();
    let mut folders_listed = BTreeSet::new();
    let mut managers_current = BTreeSet::new();
    let unread = Journal::new(paths.journal())
        .open_steps()?
        .contains(MANAGER_RELOAD);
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
        let dropin = paths.user_manager_dropin(app_uid(app));
        if !unread && files::read_optional(&dropin)? == Some(manager_text()) {
            managers_current.insert(app.clone());
        }
    }
    Ok(Observed {
        tools_due: tools::due(paths, &built_from, &commit)?,
        apparmor: tools::has_apparmor(paths),
        sshd_current: sshd == Some(sshd_text())
            && tries == Some(tries_text())
            && !Journal::new(paths.journal())
                .open_steps()?
                .contains("sshd-reload"),
        accounts: Accounts::load(&paths.passwd())?,
        groups: Accounts::load(&paths.group())?,
        subuids: SubIds::load(&paths.subuid())?,
        subgids: SubIds::load(&paths.subgid())?,
        request,
        state,
        commit,
        keys_current,
        folders_listed,
        managers_current,
        held_back: ctx.held_back.borrow().clone(),
    })
}

/// The private routes of an app as the state keeps it: the wanted ones that were not set by
/// hand, then any the state has that the request lacks. Only the services phase removes a
/// route, after its Service is gone, so this phase never forgets one.
fn private_for(
    wanted: &RequestApp,
    recorded: Option<&StateApp>,
    held_back: &BTreeSet<ServiceName>,
) -> Vec<PrivateRoute> {
    let mut routes: Vec<PrivateRoute> = wanted_routes(wanted)
        .filter(|route| !held_back.contains(&route.name))
        .collect();
    for route in recorded.map_or(&[][..], |r| &r.private[..]) {
        if !routes.iter().any(|r| r.name == route.name) {
            routes.push(route.clone());
        }
    }
    routes
}

/// Refuses what no change could make right, before the first change: an account or a record
/// with another number than the app's name gives, a number someone else holds, and sub-ids
/// someone else has. The group's number is checked too: useradd gives the app's group the
/// uid's number only when no group holds it.
fn check_accounts(seen: &Observed, apps: &BTreeMap<AppName, StateApp>) -> Result<()> {
    let mut earlier: BTreeMap<Uid, &AppName> = BTreeMap::new();
    for app in seen.request.apps.keys() {
        let name = user(app.as_str());
        let n = app_uid(app);
        let have = seen.accounts.uid_of(&name);
        let recorded = apps.get(app).map(|a| u32::from(a.uid));
        if let Some(x) = [have, recorded]
            .into_iter()
            .flatten()
            .find(|x| *x != u32::from(n))
        {
            return Err(Error::failure(format!(
                "users: {name} has uid {x}, expected {n} from its name"
            )));
        }
        if let Some(g) = seen.accounts.gid_of(&name).filter(|g| *g != u32::from(n)) {
            return Err(Error::failure(format!(
                "users: {name} has gid {g}, expected {n} from its name"
            )));
        }
        // A rerun after a crash between useradd and the state write finds the app's own
        // account and group at the number: those are not someone else's.
        let holder = apps
            .iter()
            .find(|(other, recorded)| *other != app && recorded.uid == n)
            .map(|(other, recorded)| {
                let holder = user(other.as_str());
                if recorded.retired {
                    format!("{holder} (retired)")
                } else {
                    holder
                }
            })
            .or_else(|| earlier.get(&n).map(|other| user(other.as_str())))
            .or_else(|| seen.accounts.holder_of(n.into(), &name).map(str::to_owned))
            .or_else(|| seen.groups.holder_of(n.into(), &name).map(str::to_owned));
        if let Some(holder) = holder {
            return Err(Error::failure(format!(
                "users: {name} would have uid {n}, which {holder} has: rename app {app}"
            )));
        }
        earlier.insert(n, app);
        let range = sub_range(n);
        // Another wanted app's lines are made right in this run, so they do not count.
        let ours = |owner: &str| {
            owner
                .strip_prefix(APP_USER_PREFIX)
                .is_some_and(|a| seen.request.apps.keys().any(|k| k.as_str() == a))
        };
        for (ids, file) in [(&seen.subuids, SUBUID), (&seen.subgids, SUBGID)] {
            if let Some(owner) = ids.overlapping(range, ours) {
                let (first, last) = range;
                return Err(Error::failure(format!(
                    "users: {name}'s sub-ids {first}-{last} overlap those of {owner} in {file}"
                )));
            }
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
    for (app, wanted) in &request.apps {
        let recorded = apps.get(app);
        let entry = Entry {
            environment: wanted.environment.clone(),
            private: private_for(wanted, recorded, &seen.held_back),
        };
        let name = user(app.as_str());
        let uid = app_uid(app);
        let range = vec![sub_range(uid)];
        let ranges_due =
            seen.subuids.ranges_of(&name) != range || seen.subgids.ranges_of(&name) != range;
        let verb = match (seen.accounts.uid_of(&name), recorded) {
            (None, _) => Some(Verb::Create),
            (Some(_), None) => Some(Verb::Adopt),
            (Some(_), Some(r)) if r.retired => Some(Verb::Restore),
            (Some(_), Some(r)) => {
                let same = r.environment == entry.environment
                    && r.private.len() == entry.private.len()
                    && r.private.iter().all(|route| entry.private.contains(route));
                (!same || ranges_due).then_some(Verb::Update)
            }
        };
        if let Some(verb) = verb {
            list.push(Change::App {
                verb,
                app: app.clone(),
                uid,
                entry,
            });
        }
        if !seen.managers_current.contains(app) {
            list.push(Change::Manager(app.clone(), uid));
        }
        if !seen.keys_current.contains(app) {
            list.push(Change::Key(app.clone()));
        }
        if wanted.environment.is_some() && !seen.folders_listed.contains(app) {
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
