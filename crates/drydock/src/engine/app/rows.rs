//! The plan of an app action: the rows in the order the run takes them, the title, and the
//! request the server is asked with.

use std::ops::Range;

use drydock_core::error::Result;
use drydock_core::request::{Did, Request, RequestStorage, WireToken};
use drydock_core::types::{AppName, DeployKey, Hostname, ServiceName, StepName};

use super::{Change, Job};
use crate::engine::plan::{Account, Plan, SSH_KEY, Step, TOKEN, Verb};
use crate::engine::secrets::left_by_a_purge;
use crate::model::{App, ServerFile};
use crate::remote::Planned;
use crate::server_request;
use crate::tofu::Summary;

// The server's plan compares the key, so an add, or an update that replaces a key, asks for its
// plan before the key exists with this one, valid and no one's: the plan lists the same rows the
// apply will.
pub(in crate::engine) const PLACEHOLDER_KEY: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIexampleexampleexampleexampleexampleexamplee placeholder";

// What the plan was made from, which the run goes on with.
pub(super) struct Built {
    pub(super) plan: Plan,
    // Whether the first row makes the login key pair.
    pub(super) makes_key: bool,
    // The DNS records that an apply of their own deletes first of all (see switch.rs).
    pub(super) goes_first: Vec<String>,
    // The row of that apply, when the connector's stop comes between it and the rest.
    pub(super) host_down: Option<usize>,
    // The row that stops the tunnel connector, once the last public app's host is down.
    pub(super) connector: Option<usize>,
    // The plan's row of the server's call, which stands for all of the server's own steps (they
    // are told when it is done); empty when the server has nothing to do.
    pub(super) server_rows: Range<usize>,
    // The rows OpenTofu's apply does; the DNS records too when `host_down` is no row.
    pub(super) apply: Range<usize>,
    // The rows that wait for a private name to answer, each with its name.
    pub(super) waits: Vec<(usize, ServiceName)>,
    // The token the state held when the plan was made, which the server's request carries.
    pub(super) token: Option<WireToken>,
    // Whether the server lacks the token of an app's Environment, which the request then brings.
    pub(super) needs_tokens: bool,
    // What OpenTofu's apply changes, by object.
    pub(super) changes: Summary,
}

pub(super) fn describe(app: &App) -> String {
    let mut parts = vec![format!("port {}", app.port)];
    parts.extend(app.private.iter().map(|name| format!("private {name}")));
    parts.extend(app.public.iter().map(|host| format!("public {host}")));
    parts.join(", ")
}

// What a switch makes of each address it names.
fn describe_the_switch(job: &Job, wanted: &App) -> String {
    let named = wanted.addresses().filter(|it| job.names(it.service));
    let mut said: Vec<String> = named
        .map(|it| {
            let mut parts = vec![format!("port {}", it.port)];
            parts.extend(it.private.map(|name| format!("private {name}")));
            parts.extend(it.public.map(|host| format!("public {host}")));
            match it.service {
                None => parts.join(", "),
                Some(service) => format!("service {service}: {}", parts.join(", ")),
            }
        })
        .collect();
    let gone = (job.named.iter().flatten()).filter(|it| !wanted.services.contains_key(*it));
    said.extend(gone.map(|service| format!("service {service}: removed")));
    said.join("; ")
}

fn title(job: &Job) -> String {
    match &job.change {
        Change::Add(wanted) => format!(
            "Add app {} to {} ({})",
            job.app,
            job.server,
            describe(wanted)
        ),
        Change::Switch(wanted) => format!(
            "Change the addresses of app {} on {} ({})",
            job.app,
            job.server,
            describe_the_switch(job, wanted)
        ),
        Change::Remove { .. } => format!("Remove app {} from {}", job.app, job.server),
    }
}

pub(super) fn step(account: Account, verb: Verb, target: String) -> Step {
    Step {
        account,
        verb,
        target,
        undo: None,
        server: None,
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

// The row that takes the app's kept token out of 1Password, with what stays there.
pub(super) fn token_removal(app: &AppName) -> Step {
    Step {
        footnote: Some(left_by_a_purge(app)),
        ..step(Account::OnePassword, Verb::Remove, format!("{TOKEN}{app}"))
    }
}

// How a step of the server's program is worded, as `kind: name`.
pub(in crate::engine) fn target_of(step: &StepName, app: Option<&AppName>) -> String {
    let (kind, name) = match (step.as_str(), app) {
        ("bundle", _) => ("program", "drydock-server"),
        ("tool", _) => ("command", "drydock-server"),
        ("profile", _) => ("profile", "drydock"),
        ("units", _) => ("unit", "secrets"),
        ("tools", _) => ("tools", "podman"),
        ("sshd", _) => ("ssh", "app logins"),
        ("key", Some(app)) => ("ssh key", app.as_str()),
        ("app-token", Some(app)) => ("1Password token", app.as_str()),
        ("app-manager", Some(app)) => ("app manager", app.as_str()),
        ("secrets-folder", Some(app)) => ("secrets folder", app.as_str()),
        ("tunnel-token", _) => ("tunnel", "token"),
        ("tunnel-unit", _) => ("tunnel", "unit"),
        ("tunnel-enable", _) => ("tunnel", "enable"),
        ("tunnel-restart", _) => ("tunnel", "restart"),
        ("security-updates", _) => ("unit", "security updates"),
        ("service", Some(app)) => ("private address", app.as_str()),
        // The server tells of no app for a name its records do not hold, and for the whole stage.
        ("service", None) => return "private address".to_owned(),
        ("services", _) => return "private addresses".to_owned(),
        (other, Some(app)) => (other, app.as_str()),
        (other, None) => return other.to_owned(),
    };
    format!("{kind}: {name}")
}

// `entry` with the addresses of `wanted`, and all else of it as it is.
pub(super) fn with_addresses(entry: &App, wanted: &App) -> App {
    App {
        private: wanted.private.clone(),
        public: wanted.public.clone(),
        services: wanted.services.clone(),
        ..entry.clone()
    }
}

// The request the server is asked with: the record as it will be after the action,
// built by the one builder every action uses. An app of the record with no login key has nothing
// on the server yet and is not in what is sent; only this app, when `planning` an add, carries
// the placeholder in place of the key the add has yet to make.
pub(super) fn request_for(
    record: &ServerFile,
    job: &Job,
    planning: bool,
    storage: Option<RequestStorage>,
) -> Result<Request> {
    let mut after = record.clone();
    match &job.change {
        Change::Add(wanted) => {
            after
                .apps
                .entry(job.app.clone())
                .or_insert_with(|| wanted.clone());
        }
        // The record still holds what the switch has yet to take down.
        Change::Switch(wanted) => {
            if let Some(entry) = after.apps.get_mut(job.app) {
                *entry = with_addresses(entry, wanted);
            }
        }
        Change::Remove { .. } => {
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
    let request = server_request::request_of(&after, storage);
    // Two apps on one port or private name are refused by the parse, which names them both; an
    // app with no key yet is parsed with the rest, so it is refused too, and then left out.
    let mut parsed = Request::parse(&serde_json::to_string(&request)?)?;
    for name in &keyless {
        parsed.apps.remove(name);
    }
    Ok(parsed)
}

// The row of the server's call: the app made, changed or removed there. A server without its
// code always has it, to install and run; a server with it has it when its plan changes something,
// or when the app's tunnel steps are still to come (its plan is made before the state holds the
// token, so it lists none of them).
fn server_row(job: &Job, held: bool, planned: &Planned, tunnel_to_come: bool) -> Option<Step> {
    let changes = match planned {
        Planned::Steps(outcome) => outcome.steps.iter().any(|done| done.did != Did::Unchanged),
        Planned::NotInstalled => true,
    };
    if !(changes || tunnel_to_come) {
        return None;
    }
    let verb = match (job.wanted(), held) {
        (None, _) => Verb::Remove,
        (Some(_), false) => Verb::Create,
        (Some(_), true) => Verb::Change,
    };
    Some(step(Account::Server, verb, format!("app: {}", job.app)))
}

// The plan's rows, in the order the run takes them: the key pair, the host that goes down
// alone and the tunnel connector's stop, the addresses OpenTofu's apply changes, the server's, the
// wait for the Service,
// the purge's, the key item's removal, the record's. A purge writes the record before it deletes
// the two items and tells the record's row last (see remove.rs).
pub(super) fn app_plan(
    job: &Job,
    record: &ServerFile,
    vault: Option<&str>,
    planned: Planned,
    before: Vec<Step>,
    address: Vec<Step>,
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
    // What comes before the addresses: the host that goes down alone, and the connector's stop.
    let first = steps.len();
    let place = |account| Some(first + before.iter().position(|row| row.account == account)?);
    let (host_down, connector) = (place(Account::Cloudflare), place(Account::Server));
    steps.extend(before);
    let first = steps.len();
    // Where the approval of the Service is told.
    let service = made
        .iter()
        .position(|s| s.account == Account::Tailscale)
        .map(|at| first + at);
    steps.extend(made);
    let apply = first..steps.len();
    let first = steps.len();
    let tunnel_to_come =
        token.is_none() && job.needs_the_tunnel() && matches!(planned, Planned::Steps(_));
    steps.extend(server_row(job, held.is_some(), &planned, tunnel_to_come));
    let server_rows = first..steps.len();
    let mut waits = Vec::new();
    for it in (wanted.into_iter().flat_map(App::addresses)).filter(|it| job.names(it.service)) {
        let Some(name) = it.private else { continue };
        waits.push((steps.len(), name.clone()));
        let target = format!("answer from private address: {name}");
        steps.push(step(Account::Tailscale, Verb::Wait, target));
    }
    // The approval is a footnote of the row that makes the Service: no row of the plan is the
    // person's. An app's plan refuses a rebuilt machine, so an approval is owed only for a
    // Service made here.
    if let Some(at) = service
        && !approve.is_empty()
    {
        let notes: Vec<&str> = approve.iter().map(|row| row.target.as_str()).collect();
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
    Built {
        plan: Plan {
            title: title(job),
            steps,
        },
        makes_key,
        goes_first: Vec::new(),
        host_down,
        connector,
        server_rows,
        apply,
        waits,
        token,
        needs_tokens: false,
        changes: Summary::default(),
    }
}

// The hosts of other apps that the plan leaves down, under the last row too.
pub(super) fn note_what_stays_down(built: &mut Built, hosts: Vec<String>) {
    let record = (built.plan.steps.last_mut()).expect("a plan ends with the record");
    let said: Vec<String> = record.footnote.take().into_iter().chain(hosts).collect();
    record.footnote = (!said.is_empty()).then(|| said.join(" "));
}

// What a switch makes of who can reach the app, under the last row, which every plan has: a plan
// that finishes a cut run may hold no row of an address any more.
pub(super) fn note_who_can_reach_it(
    built: &mut Built,
    job: &Job,
    record: &ServerFile,
    tailnet: &str,
    first_service: bool,
) {
    let (Change::Switch(wanted), Some(held)) = (&job.change, record.apps.get(job.app)) else {
        return;
    };
    let mut said = Vec::new();
    for it in wanted.addresses().filter(|it| job.names(it.service)) {
        let what = it.name(job.app);
        if let Some(host) = it.public {
            said.push(format!(
                "Anyone on the Internet can reach {what} at {host}: drydock puts no login in front of it."
            ));
        }
        if let Some(name) = it.private {
            said.push(format!(
                "The devices your tailnet's policy lets in can reach {what} at {name}.{tailnet}."
            ));
        }
    }
    let stays: Vec<&Hostname> = wanted.hosts().collect();
    let gone = held.hosts().filter(|host| !stays.contains(host));
    said.extend(gone.map(|host| format!("{host} stops working.")));
    let names = |app: &App| -> Vec<ServiceName> {
        (app.addresses().filter_map(|it| it.private.cloned())).collect()
    };
    let stays = names(wanted);
    let gone = names(held).into_iter().filter(|name| !stays.contains(name));
    said.extend(gone.map(|name| format!("{name}.{tailnet} stops working.")));
    if first_service {
        said.push("This is the first service in this vault: from now on every other Mac that uses it needs drydock 0.11 or newer. Run drydock update there.".to_owned());
    }
    let record = built
        .plan
        .steps
        .last_mut()
        .expect("a plan ends with the record");
    record.footnote = Some(said.join(" "));
}

// A purge deletes the token kept for the app, in the row before the record's, and says what of its
// secrets it leaves. An app without secrets has neither.
pub(super) fn add_the_secrets(built: &mut Built, job: &Job, record: &ServerFile, kept_token: bool) {
    if !job.purge() {
        return;
    }
    let steps = &mut built.plan.steps;
    let last = steps.len() - 1;
    let held = record.apps.get(job.app);
    if kept_token {
        steps.insert(last, token_removal(job.app));
    } else if held.is_some_and(|held| held.environment.is_some()) {
        steps[last - 1].footnote = Some(left_by_a_purge(job.app));
    }
}

// A removal keeps what the app has on the server's volume, which the last row says; a purge
// deletes it, which its own row says.
pub(super) fn note_the_data_folder(built: &mut Built, job: &Job, storage: Option<&RequestStorage>) {
    let (None, Some(storage)) = (job.wanted(), storage) else {
        return;
    };
    let (app, volume) = (job.app, &storage.volume);
    let steps = &mut built.plan.steps;
    if job.purge() {
        let purge = &mut steps[built.server_rows.end];
        purge.target = format!("user, home and data folder: {app}");
        purge.footnote = Some(format!(
            "Deleted: /data/{app} on volume {volume} and all data in it"
        ));
    } else {
        let record = steps.last_mut().expect("a plan ends with the record");
        record.footnote = Some(format!("Kept: /data/{app} on volume {volume}"));
    }
}
