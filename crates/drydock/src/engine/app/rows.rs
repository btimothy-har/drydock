//! The plan of an app action: the rows in the order the run takes them, the title, and the
//! request the server is asked with.

use std::ops::Range;

use drydock_core::error::Result;
use drydock_core::request::{Did, Outcome, Request, WireToken};
use drydock_core::types::{AppName, DeployKey, StepName};

use super::Job;
use crate::engine::plan::{
    Account, Plan, SERVER_INSTALL, SSH_KEY, Step, TUNNEL_CONNECTOR, Verb, install_footnote,
};
use crate::model::{App, ServerFile};
use crate::remote::Planned;
use crate::server_request;

// The server's plan compares the key, so an add asks for its plan before the key exists with
// this one, valid and no one's: the plan lists the same rows the apply will.
const PLACEHOLDER_KEY: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIexampleexampleexampleexampleexampleexamplee placeholder";

// What the plan was made from, which the run goes on with.
pub(super) struct Built {
    pub(super) plan: Plan,
    pub(super) planned: Planned,
    // Whether the first row makes the login key pair.
    pub(super) makes_key: bool,
    // The row that stops the tunnel connector, which a remove of the last public app takes first.
    pub(super) connector: Option<usize>,
    // The plan's rows of the server's call, and the name the server gives each of those steps,
    // in plan order; none for a server without its code, where the one install row stands for
    // all of the server's own.
    pub(super) server_rows: Range<usize>,
    pub(super) server_step_names: Vec<ServerStep>,
    // The rows OpenTofu's one apply does.
    pub(super) apply: Range<usize>,
    // The row that waits for the Service to answer, for a private name.
    pub(super) wait: Option<usize>,
    // The token the state held when the plan was made, which the server's request carries.
    pub(super) token: Option<WireToken>,
}

// How the server names a step: the program's step and the app it is about.
pub(super) type ServerStep = (StepName, Option<AppName>);

// What the person does for an address row that is theirs, in the words of the row: where, and that
// it is only needed when the tailnet's policy has not approved it.
fn console_note(row: &str) -> String {
    let what = row.split_once(", unless ").map_or(row, |(what, _)| what);
    format!("{what} in Tailscale's console, unless your tailnet's policy does it")
}

pub(super) fn describe(app: &App) -> String {
    let mut parts = vec![format!("port {}", app.port)];
    parts.extend(app.private.iter().map(|name| format!("private {name}")));
    parts.extend(app.public.iter().map(|host| format!("public {host}")));
    parts.join(", ")
}

fn title(job: &Job) -> String {
    match job.wanted() {
        Some(wanted) => format!(
            "Add app {} to {} ({})",
            job.app,
            job.server,
            describe(wanted)
        ),
        None => format!("Remove app {} from {}", job.app, job.server),
    }
}

pub(super) fn step(account: Account, verb: Verb, target: String) -> Step {
    Step {
        account,
        verb,
        target,
        undo: None,
        footnote: None,
    }
}

// The row that takes the app's login key out of 1Password.
pub(super) fn key_removal(app: &AppName) -> Step {
    step(
        Account::OnePassword,
        Verb::Remove,
        format!("{SSH_KEY}{app}"),
    )
}

// How a plan shows a step of the server's program, as `kind: name`; the run matches by
// `ServerStep`.
pub(super) fn target_of(step: &StepName, app: Option<&AppName>) -> String {
    let (kind, name) = match (step.as_str(), app) {
        ("bundle", _) => ("program", "drydock-server"),
        ("tool", _) => ("command", "drydock-server"),
        ("op-token", _) => ("token", "1Password"),
        ("profile", _) => ("profile", "drydock"),
        ("units", _) => ("service", "secrets"),
        ("op-check", _) => ("access", "1Password"),
        ("tools", _) => ("tools", "podman"),
        ("sshd", _) => ("ssh", "app logins"),
        ("vault", _) => ("vault", "name"),
        ("key", Some(app)) => ("ssh key", app.as_str()),
        ("secrets-folder", Some(app)) => ("secrets folder", app.as_str()),
        ("tunnel-token", _) => ("tunnel", "token"),
        ("tunnel-unit", _) => ("tunnel", "unit"),
        ("tunnel-enable", _) => ("tunnel", "enable"),
        ("tunnel-restart", _) => ("tunnel", "restart"),
        (other, Some(app)) => (other, app.as_str()),
        (other, None) => return other.to_owned(),
    };
    format!("{kind}: {name}")
}

// The request the server is asked with: the record as it will be after the add or the removal,
// built by the one builder every action uses. An app of the record with no login key has nothing
// on the server yet and is not in what is sent; only this app, when `planning` an add, carries
// the placeholder in place of the key the add has yet to make.
pub(super) fn request_for(record: &ServerFile, job: &Job, planning: bool) -> Result<Request> {
    let mut after = record.clone();
    match job.wanted() {
        Some(wanted) => {
            after
                .apps
                .entry(job.app.clone())
                .or_insert_with(|| wanted.clone());
        }
        None => {
            after.apps.remove(job.app);
        }
    }
    let mut keyless = Vec::new();
    for (name, app) in &mut after.apps {
        if app.login_key.is_none() {
            if !(planning && name == job.app) {
                keyless.push(name.clone());
            }
            app.login_key =
                Some(DeployKey::try_from(PLACEHOLDER_KEY.to_owned()).expect("a valid key"));
        }
    }
    let request = server_request::request_of(job.server, &after, None);
    // Two apps on one port or private name are refused by the parse, which names them both; an
    // app with no key yet is parsed with the rest, so it is refused too, and then left out.
    let mut parsed = Request::parse(&serde_json::to_string(&request)?)?;
    for name in &keyless {
        parsed.apps.remove(name);
    }
    Ok(parsed)
}

// The steps of a server's plan that change something, each with its verb and name.
fn changes(outcome: &Outcome) -> impl Iterator<Item = (Verb, ServerStep)> + '_ {
    outcome.steps.iter().filter_map(|done| {
        let verb = match done.did {
            Did::Created => Verb::Create,
            Did::Changed => Verb::Change,
            Did::Removed => Verb::Remove,
            Did::Unchanged => return None,
        };
        Some((verb, (done.step.clone(), done.app.clone())))
    })
}

// The rows of the server's call: what its plan says it would change, or its install, with which
// the server's own steps are done and then listed.
fn server_rows(planned: &Planned) -> Vec<Step> {
    match planned {
        Planned::Steps(outcome) => changes(outcome)
            .map(|(verb, (name, app))| step(Account::Server, verb, target_of(&name, app.as_ref())))
            .collect(),
        Planned::NotInstalled => {
            vec![Step {
                footnote: install_footnote(),
                ..step(Account::Server, Verb::Install, SERVER_INSTALL.into())
            }]
        }
    }
}

// The plan's rows, in the order the run takes them: the key pair, the tunnel connector's stop, the
// addresses OpenTofu's apply changes, the server's, the wait for the Service,
// the purge's, the key item's removal, the record's. A purge writes the record before it deletes
// the key item and tells the record's row last (see remove.rs).
pub(super) fn app_plan(
    job: &Job,
    record: &ServerFile,
    vault: Option<&str>,
    planned: Planned,
    address: Vec<Step>,
    connector: Option<Step>,
    token: Option<WireToken>,
) -> Built {
    let (app, server, wanted) = (job.app, job.server, job.wanted());
    let held = record.apps.get(app);
    // Only an add makes the pair, and an add has its client, so it has the vault.
    let key_vault = vault
        .filter(|_| job.wanted().is_some() && held.is_none_or(|held| held.login_key.is_none()));
    let makes_key = key_vault.is_some();
    let mut steps = Vec::new();
    if key_vault.is_some() {
        let target = format!("{SSH_KEY}{app}");
        steps.push(step(Account::OnePassword, Verb::Create, target));
    }
    let (approve, made): (Vec<Step>, Vec<Step>) =
        address.into_iter().partition(|s| s.verb == Verb::ByHand);
    let connector = connector.map(|row| {
        steps.push(row);
        steps.len() - 1
    });
    let first = steps.len();
    // Where the approval of the Service is told.
    let service = made
        .iter()
        .position(|s| s.account == Account::Tailscale)
        .map(|at| first + at);
    steps.extend(made);
    let apply = first..steps.len();
    let first = steps.len();
    steps.extend(server_rows(&planned));
    // The server lists its own tunnel steps once its request carries the token, so until the
    // state holds one the plan lists the connector itself.
    if token.is_none()
        && wanted.is_some_and(|w| w.public.is_some())
        && matches!(planned, Planned::Steps(_))
    {
        steps.push(step(
            Account::Server,
            Verb::Install,
            TUNNEL_CONNECTOR.into(),
        ));
    }
    let server_rows = first..steps.len();
    let wait = wanted.and_then(|w| w.private.as_ref()).map(|_| {
        steps.push(step(
            Account::Tailscale,
            Verb::Wait,
            "response from service".to_owned(),
        ));
        steps.len() - 1
    });
    // The approval is a footnote of the row that makes the Service: no row of the plan is the
    // person's. An app's plan refuses a rebuilt machine, so an approval is owed only for a
    // Service made here.
    if let Some(at) = service
        && !approve.is_empty()
    {
        let notes: Vec<String> = approve
            .iter()
            .map(|row| console_note(&row.target))
            .collect();
        steps[at].footnote = Some(notes.join("; "));
    }
    // An app new to the record is undone by removing it; the record's row has no undo.
    if held.is_none() {
        let undo = format!("remove app {app} from {server}, then purge its account and home");
        steps.iter_mut().for_each(|s| s.undo = Some(undo.clone()));
    }
    if job.purge() {
        let target = format!("user and home: {app}");
        steps.push(step(Account::Server, Verb::Remove, target));
        steps.push(key_removal(app));
    }
    steps.push(step(
        Account::OnePassword,
        Verb::Record,
        format!("app: {app}"),
    ));
    let server_step_names = match &planned {
        Planned::Steps(outcome) => changes(outcome).map(|(_, name)| name).collect(),
        Planned::NotInstalled => Vec::new(),
    };
    Built {
        plan: Plan {
            title: title(job),
            steps,
        },
        planned,
        makes_key,
        connector,
        server_rows,
        server_step_names,
        apply,
        wait,
        token,
    }
}
