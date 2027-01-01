//! The services phase: this server's private routes as Tailscale Services. Plan and apply
//! share one list of steps, so they report the same steps and the same notes for Services they
//! leave alone; a converged server reports nothing else.
//!
//! Only a name drydock owns is ever removed or changed: one the state file records under an app,
//! or one whose `service-set` step is open in the journal. A live Service drydock does not own is
//! named in a note and left alone, and a wanted route whose Service was set by hand at another
//! port is handed to the users phase as held back, so the state never records it. The phase
//! runs before the users phase rewrites the state, because removal needs the old names in it.
//! It opens `service-set <name>` before it sets a Service, so a run that dies after the set
//! cannot make drydock take its own Service for one set by hand. The step is closed once the
//! route is in the state: by this phase when the state holds the app, by the users phase
//! otherwise. It takes a route out of the state: after the Service is cleared, or at once when
//! it was never live, and closes the step of a name that leaves drydock's hands.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use super::journal::Journal;
use super::{Ctx, Report, require_root, wanted_routes};
use drydock_core::error::{Error, Result};
use drydock_core::process::{Cmd, Program};
use drydock_core::request::Did;
use drydock_core::state::{PrivateRoute, State};
use drydock_core::types::{AppName, Port, ServiceName};

const DRAIN_WAIT_VAR: &str = "DRYDOCK_SERVICES_DRAIN_WAIT";
const DEFAULT_DRAIN_WAIT_SECONDS: u64 = 30;
const SERVICE_PREFIX: &str = "svc:";
const SERVICE_SET: &str = "service-set";

/// The seconds to wait between draining a Service and clearing it, from the value of
/// `DRYDOCK_SERVICES_DRAIN_WAIT`: unset or empty is 30, anything else must be whole seconds.
pub fn drain_wait(value: Option<&str>) -> Result<Duration> {
    match value {
        None | Some("") => Ok(Duration::from_secs(DEFAULT_DRAIN_WAIT_SECONDS)),
        Some(v) if v.bytes().all(|b| b.is_ascii_digit()) => v
            .parse()
            .map(Duration::from_secs)
            .map_err(|_| Error::failure(format!("{DRAIN_WAIT_VAR} is too large"))),
        Some(_) => Err(Error::failure(format!(
            "{DRAIN_WAIT_VAR} must be a whole number of seconds"
        ))),
    }
}

enum Step {
    Add {
        name: ServiceName,
        port: Port,
    },
    Change {
        name: ServiceName,
        port: Port,
    },
    Remove {
        name: ServiceName,
    },
    /// A name the state records that is neither wanted nor live: nothing to clear, so it only
    /// leaves the state.
    Forget {
        name: ServiceName,
    },
}

impl Step {
    fn name(&self) -> &ServiceName {
        match self {
            Step::Add { name, .. }
            | Step::Change { name, .. }
            | Step::Remove { name, .. }
            | Step::Forget { name } => name,
        }
    }

    fn did(&self) -> Did {
        match self {
            Step::Add { .. } => Did::Created,
            Step::Change { .. } => Did::Changed,
            Step::Remove { .. } | Step::Forget { .. } => Did::Removed,
        }
    }
}

impl Seen {
    /// The app a Service is reported for: the wanted route's app, else the app of the state
    /// that holds the name.
    fn owner(&self, name: &ServiceName) -> Option<&AppName> {
        let wanted = self.wanted.iter().find(|(_, route)| route.name == *name);
        let held = self
            .state
            .iter()
            .flat_map(|s| &s.apps)
            .find(|(_, app)| app.private.iter().any(|route| route.name == *name));
        wanted.map(|(app, _)| app).or(held.map(|(app, _)| app))
    }

    fn report(&self, report: &mut Report, step: &Step) {
        report.step_for("service", self.owner(step.name()), step.did(), None);
    }
}

/// What a run looks at before it decides. The live port is the text after the last colon of
/// the first proxy URL, `None` when there is no proxy URL.
struct Seen {
    /// The routes the request wants, each with its app.
    wanted: Vec<(AppName, PrivateRoute)>,
    state: Option<State>,
    /// Services whose `service-set` step is open: set, and maybe not yet recorded under an app.
    open_sets: BTreeSet<ServiceName>,
    live: BTreeMap<String, Option<String>>,
}

fn observe(ctx: &Ctx) -> Result<Seen> {
    let wanted = ctx
        .request
        .apps
        .iter()
        .flat_map(|(app, wanted)| wanted_routes(wanted).map(|route| (app.clone(), route)))
        .collect();
    let state = State::load(&ctx.paths.state_file())?;
    Ok(Seen {
        wanted,
        state,
        open_sets: open_service_sets(ctx)?,
        live: read_live(ctx)?,
    })
}

pub(crate) fn service_set(name: &ServiceName) -> String {
    format!("{SERVICE_SET} {name}")
}

fn open_service_sets(ctx: &Ctx) -> Result<BTreeSet<ServiceName>> {
    let path = ctx.paths.journal();
    let open = Journal::new(path.clone()).open_steps()?;
    open.iter()
        .filter_map(|step| step.strip_prefix(SERVICE_SET)?.strip_prefix(' '))
        .map(|name| {
            ServiceName::try_from(name.to_owned())
                .map_err(|e| Error::failure(format!("{}: {e}", path.display())))
        })
        .collect()
}

fn read_live(ctx: &Ctx) -> Result<BTreeMap<String, Option<String>>> {
    let unreadable = || Error::failure("cannot read tailscale serve status");
    let cmd = Cmd::new(Program::Tailscale).args(["serve", "status", "--json"]);
    let output = ctx.runner.run(cmd).map_err(|_| unreadable())?;
    if output.status != 0 {
        return Err(unreadable());
    }
    let status: serde_json::Value =
        serde_json::from_slice(&output.stdout).map_err(|_| unreadable())?;
    let status = status.as_object().ok_or_else(unreadable)?;
    let mut live = BTreeMap::new();
    for (key, service) in status
        .get("Services")
        .and_then(|s| s.as_object())
        .into_iter()
        .flatten()
    {
        if let Some(name) = key.strip_prefix(SERVICE_PREFIX) {
            live.insert(name.to_owned(), first_port(service));
        }
    }
    Ok(live)
}

fn first_port(service: &serde_json::Value) -> Option<String> {
    let proxy = service
        .get("Web")?
        .as_object()?
        .values()
        .filter_map(|web| web.get("Handlers")?.as_object())
        .flat_map(|handlers| handlers.values())
        .find_map(|handler| handler.get("Proxy")?.as_str())?;
    let after_colon = proxy.rsplit_once(':').map_or(proxy, |(_, port)| port);
    let port = after_colon
        .split_once('/')
        .map_or(after_colon, |(port, _)| port);
    (!port.is_empty()).then(|| port.to_owned())
}

struct Plan {
    steps: Vec<Step>,
    /// Live Services drydock will not touch, as notes.
    notes: Vec<String>,
    /// The wanted names among them: a Service drydock did not set must not become drydock's.
    held_back: BTreeSet<ServiceName>,
}

fn plan_of(seen: &Seen) -> Plan {
    let wanted: BTreeMap<ServiceName, Port> = seen
        .wanted
        .iter()
        .map(|(_, route)| (route.name.clone(), route.port))
        .collect();
    let owned: BTreeSet<ServiceName> = seen
        .state
        .iter()
        .flat_map(|state| state.apps.values())
        .flat_map(|app| &app.private)
        .map(|route| route.name.clone())
        .chain(seen.open_sets.iter().cloned())
        .collect();
    let names: BTreeSet<&str> = wanted
        .keys()
        .chain(&owned)
        .map(ServiceName::as_str)
        .chain(seen.live.keys().map(String::as_str))
        .collect();
    let mut plan = Plan {
        steps: Vec::new(),
        notes: Vec::new(),
        held_back: BTreeSet::new(),
    };
    for name in names {
        let live = seen.live.get(name);
        let shown = live.and_then(|port| port.as_deref()).unwrap_or("?");
        match (wanted.get_key_value(name), live, owned.get(name)) {
            (Some((name, port)), None, _) => plan.steps.push(Step::Add {
                name: name.clone(),
                port: *port,
            }),
            (Some((name, port)), Some(from), recorded)
                if from.as_deref() != Some(&port.to_string()) =>
            {
                if recorded.is_some() {
                    plan.steps.push(Step::Change {
                        name: name.clone(),
                        port: *port,
                    });
                } else {
                    plan.held_back.insert(name.clone());
                    plan.notes.push(format!(
                        "Tailscale Service {name} set by hand at :{shown}, left alone: the request wants it but the state file does not record it"
                    ));
                }
            }
            (None, Some(_), Some(name)) => {
                plan.steps.push(Step::Remove { name: name.clone() });
            }
            (None, Some(_), None) => plan
                .notes
                .push(format!("Tailscale Service {name} set by hand, left alone")),
            (None, None, Some(name)) => plan.steps.push(Step::Forget { name: name.clone() }),
            _ => {}
        }
    }
    plan
}

/// The steps the phase would take, then a note for each Service it leaves alone. It also
/// tells the users phase which wanted Services were set by hand.
pub fn plan(ctx: &Ctx, report: &mut Report) -> Result<()> {
    let seen = observe(ctx)?;
    let plan = plan_of(&seen);
    *ctx.held_back.borrow_mut() = plan.held_back.clone();
    for step in &plan.steps {
        seen.report(report, step);
    }
    plan.notes.into_iter().for_each(|note| report.note(note));
    Ok(())
}

/// How a run waits between a drain and a clear.
pub struct Io<'a> {
    pub drain_wait: Duration,
    pub pause: &'a dyn Fn(Duration),
}

fn tailscale(ctx: &Ctx, cmd: Cmd) -> bool {
    matches!(ctx.runner.run(cmd), Ok(output) if output.status == 0)
}

fn serve(ctx: &Ctx, name: &ServiceName, port: Port) -> bool {
    let cmd = Cmd::new(Program::Tailscale)
        .arg("serve")
        .arg(format!("--service={SERVICE_PREFIX}{name}"))
        .arg("--https=443")
        .arg(format!("http://127.0.0.1:{port}"));
    tailscale(ctx, cmd)
}

fn serve_command(ctx: &Ctx, verb: &str, name: &ServiceName) -> bool {
    let cmd = Cmd::new(Program::Tailscale)
        .args(["serve", verb])
        .arg(format!("{SERVICE_PREFIX}{name}"));
    tailscale(ctx, cmd)
}

/// Makes the Services match. It tries every step, so one failure hides no other, reports each
/// Service it set or took away, records each Service it set and takes each removed name out of
/// the state, and then fails once naming every Service it could not set.
pub fn apply_with(ctx: &Ctx, io: &mut Io, report: &mut Report) -> Result<()> {
    require_root(ctx.runner, "apply")?;
    let seen = observe(ctx)?;
    let journal = Journal::new(ctx.paths.journal());
    let plan = plan_of(&seen);
    *ctx.held_back.borrow_mut() = plan.held_back.clone();
    plan.notes.iter().for_each(|note| report.note(note.clone()));
    let mut gone: BTreeSet<ServiceName> = BTreeSet::new();
    let mut set: Vec<(&AppName, &PrivateRoute)> = Vec::new();
    let mut failed = Vec::new();
    for step in &plan.steps {
        match step {
            Step::Add { name, port } | Step::Change { name, port, .. } => {
                journal.start(&service_set(name))?;
                if serve(ctx, name, *port) {
                    let owner = seen
                        .wanted
                        .iter()
                        .find(|(_, route)| route.name == *name)
                        .map(|(app, route)| (app, route));
                    set.extend(owner);
                    seen.report(report, step);
                } else {
                    failed.push(format!("{name} (serve)"));
                }
            }
            Step::Forget { name } => {
                gone.insert(name.clone());
                seen.report(report, step);
            }
            Step::Remove { name, .. } => {
                if !serve_command(ctx, "drain", name) {
                    failed.push(format!("{name} (drain)"));
                    continue;
                }
                (io.pause)(io.drain_wait);
                if serve_command(ctx, "clear", name) {
                    gone.insert(name.clone());
                    seen.report(report, step);
                } else {
                    failed.push(format!("{name} (clear)"));
                }
            }
        }
    }
    // A name in `gone` comes from the state or the open steps, so one of them changes. A
    // Service just set is recorded under its app when the state has the app; otherwise its
    // step stays open until the users phase records the app.
    let mut state = seen.state.clone();
    for app in state.iter_mut().flat_map(|s| s.apps.values_mut()) {
        app.private.retain(|route| !gone.contains(&route.name));
    }
    for &(app, route) in &set {
        if let Some(recorded) = state.as_mut().and_then(|s| s.apps.get_mut(app))
            && !recorded.private.contains(route)
        {
            recorded.private.retain(|r| r.name != route.name);
            recorded.private.push(route.clone());
        }
    }
    // The state alone says a Service is drydock's once it records the route, so an open step of
    // a recorded route is closed here, also one that a run killed after saving the state left.
    let held: BTreeSet<&ServiceName> = state
        .iter()
        .flat_map(|s| s.apps.values())
        .flat_map(|app| app.private.iter().map(|route| &route.name))
        .collect();
    let closing: Vec<ServiceName> = gone
        .iter()
        .chain(
            seen.open_sets
                .iter()
                .chain(set.iter().map(|(_, route)| &route.name))
                .filter(|name| held.contains(name)),
        )
        .cloned()
        .collect();
    if let Some(state) = state.filter(|s| seen.state.as_ref() != Some(s)) {
        state.save(&ctx.paths.state_file())?;
    }
    for name in &closing {
        journal.done(&service_set(name))?;
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(Error::failure(format!(
            "Tailscale Services not set: {}",
            failed.join(", ")
        )))
    }
}

pub fn apply(ctx: &Ctx, report: &mut Report) -> Result<()> {
    let wait = std::env::var_os(DRAIN_WAIT_VAR).map(|v| v.to_string_lossy().into_owned());
    let mut io = Io {
        drain_wait: drain_wait(wait.as_deref())?,
        pause: &std::thread::sleep,
    };
    apply_with(ctx, &mut io, report)
}
