//! What the server program does. The platform (the bundle, the tool, the profile and
//! the units) comes first; the rows of `PHASES` follow it. `drydock-server plan` and
//! `apply` fill one `Report` with the steps, notes and failure of the platform and then of each
//! row, and print it as one `Outcome` document.

mod accounts;
pub mod admin;
mod app_tokens;
mod apt;
pub mod bundle;
mod data;
pub mod journal;
pub mod moving;
pub mod platform;
mod report;
pub mod secrets;
pub mod services;
mod storage;
mod system;
pub mod tailnet;
pub mod tailscale;
mod tools;
pub mod tunnel;
pub mod ubuntu;
pub mod update;
pub mod updates;
pub mod users;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::io::{BufRead, Read, Write};
use std::path::Path;

use drydock_core::cli::{self, Spec};
use drydock_core::error::{Error, Result};
use drydock_core::paths::Paths;
use drydock_core::process::{Cmd, Program, Runner, Secret};
use drydock_core::request::{Request, RequestApp, WireToken};
use drydock_core::state::{PrivateRoute, State};
use drydock_core::types::{AppName, DiskSerial, ServiceName, StageDir, TailscaleVersion};
use journal::Journal;

pub use accounts::app_uid;
pub use report::Report;

/// What every phase is given. Reading and writing the state file is the business of the
/// phase that needs it.
pub struct Ctx<'a> {
    pub paths: &'a Paths,
    pub runner: &'a Runner,
    pub stage: &'a Path,
    /// What the Mac asked for, read once from standard input.
    pub request: &'a Request,
    /// The running program's own file, which says where in the Nix store the tool is.
    pub exe: &'a Path,
    /// Set by the services phase for the phases after it: the wanted Services that were set
    /// by hand and are left alone, which the state must not record.
    pub held_back: RefCell<BTreeSet<ServiceName>>,
}

pub struct Phase {
    pub name: &'static str,
    /// What this phase would do, as steps and notes on the report; an error ends the run.
    pub plan: fn(&Ctx, &mut Report) -> Result<()>,
    pub apply: fn(&Ctx, &mut Report) -> Result<()>,
}

/// Refuses an ordinary user: the commands that change the machine run under sudo, and the
/// first thing each of them does is ask whose it is.
pub fn require_root(runner: &Runner, command: &str) -> Result<()> {
    let root = matches!(
        runner.run(Cmd::new(Program::Id).arg("-u")),
        Ok(out) if out.status == 0 && out.stdout.trim_ascii() == b"0"
    );
    if root {
        Ok(())
    } else {
        Err(Error::failure(format!("{command} must run as root")))
    }
}

pub(crate) fn systemctl(runner: &Runner, args: &[&str]) -> Result<()> {
    match runner.run(Cmd::new(Program::Systemctl).args(args))?.status {
        0 => Ok(()),
        status => Err(Error::failure(format!(
            "systemctl {} failed (exit {status})",
            args.join(" ")
        ))),
    }
}

/// In the order they run, after the platform: the volume first, so that a refused disk stops
/// the run before any account is changed; then the services, because removing one needs its
/// name in the state before the users phase rewrites it; the tokens before the accounts, so that
/// the token of an app that goes is gone first; the volume's folders after the accounts that own
/// them; the security updates last, as nothing rests on them.
pub const PHASES: &[Phase] = &[
    Phase {
        name: "storage",
        plan: storage::plan,
        apply: storage::apply,
    },
    Phase {
        name: "services",
        plan: services::plan,
        apply: services::apply,
    },
    Phase {
        name: "app-tokens",
        plan: app_tokens::plan,
        apply: app_tokens::apply,
    },
    Phase {
        name: "users",
        plan: users::plan,
        apply: users::apply,
    },
    Phase {
        name: "data",
        plan: data::plan,
        apply: data::apply,
    },
    Phase {
        name: "tunnel",
        plan: tunnel::plan,
        apply: tunnel::apply,
    },
    Phase {
        name: "updates",
        plan: updates::plan,
        apply: updates::apply,
    },
];

const USAGE: &str = "usage: drydock-server plan|apply --stage <dir> | purge <app> [<serial>] | set-hash <hash> | put-private <path> | stop-tunnel | storage-release | secrets run|refresh <app> | move start <volume> <serial> <new volume> <its serial>|run|status | system status|packages|run|check|start <tailscale version>|keep <tailscale version>";

const MAX_REQUEST_BYTES: u64 = 1_048_576;

/// The app's private routes as the state keeps them: each private name at its port.
pub(crate) fn wanted_routes(app: &RequestApp) -> impl Iterator<Item = PrivateRoute> {
    app.addresses().filter_map(|(port, private)| {
        Some(PrivateRoute {
            name: private?.clone(),
            port,
        })
    })
}

/// A token of the request as the `Secret` that may reach a child's standard input.
pub(crate) fn secret_of(token: Option<&WireToken>) -> Result<Option<Secret>> {
    token
        .map(|t| Secret::token(String::from(t.clone())))
        .transpose()
}

/// Reads the request to the end of standard input and refuses what is not a request
/// before anything is printed or run.
fn read_request(input: &mut impl BufRead) -> Result<Request> {
    let mut bytes = Vec::new();
    input
        .take(MAX_REQUEST_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::usage("request: cannot read standard input"))?;
    if bytes.len() as u64 > MAX_REQUEST_BYTES {
        return Err(Error::usage(format!(
            "request: larger than {MAX_REQUEST_BYTES} bytes"
        )));
    }
    if bytes.trim_ascii().is_empty() {
        return Err(Error::usage(
            "request: standard input is empty; plan and apply read the request on standard input",
        ));
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| Error::usage("request: standard input is not UTF-8 text"))?;
    Request::parse(&text).map_err(|e| Error::usage(format!("request: {e}")))
}

pub(crate) fn say(out: &mut (impl Write + ?Sized), line: &str) -> Result<()> {
    writeln!(out, "{line}").map_err(|_| Error::failure("cannot write the output"))
}

/// The command line without the program name; the result is the exit code.
pub fn run(
    args: &[String],
    paths: &Paths,
    runner: &Runner,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<i32> {
    let exe = std::env::current_exe()
        .map_err(|_| Error::failure("cannot find the path of this program"))?;
    run_with_exe(&exe, args, paths, runner, input, out)
}

/// `run` for a program that is at `exe`, so a test can put it in a scratch store.
pub fn run_with_exe(
    exe: &Path,
    args: &[String],
    paths: &Paths,
    runner: &Runner,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<i32> {
    run_phases(PHASES, exe, args, paths, runner, input, out)
}

/// `run_with_exe` with the rows of the phase table named, so a test of the platform alone
/// can leave them out.
pub fn run_phases(
    phases: &[Phase],
    exe: &Path,
    args: &[String],
    paths: &Paths,
    runner: &Runner,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<i32> {
    let Some((command, rest)) = args.split_first() else {
        return Err(Error::usage(USAGE));
    };
    match command.as_str() {
        "secrets" => secrets::run(rest, paths, runner, out),
        "plan" | "apply" => {
            let spec = Spec {
                flags: &[],
                valued: &["stage"],
                positionals: 0..=0,
            };
            let parsed = cli::parse(&spec, rest.iter().cloned())?;
            let stage = parsed
                .values
                .get("stage")
                .ok_or_else(|| Error::usage(USAGE))?;
            let stage = StageDir::try_from(stage.clone()).map_err(Error::usage)?;
            let request = read_request(input)?;
            // A state this server cannot read is refused before anything changes, as a document.
            if let Err(error) = State::load(&paths.state_file()) {
                let mut report = Report::default();
                report.stop("state", error.message);
                return report.print(out);
            }
            let ctx = Ctx {
                paths,
                runner,
                stage: Path::new(stage.as_str()),
                request: &request,
                exe,
                held_back: RefCell::default(),
            };
            match command.as_str() {
                "plan" => plan(&ctx, phases, out),
                _ => apply(&ctx, phases, out),
            }
        }
        "purge" => {
            let spec = Spec {
                flags: &[],
                valued: &[],
                positionals: 1..=2,
            };
            let mut words = cli::parse(&spec, rest.iter().cloned())?
                .positionals
                .into_iter();
            let app = AppName::try_from(words.next().unwrap_or_default()).map_err(Error::usage)?;
            let serial = words
                .next()
                .map(DiskSerial::try_from)
                .transpose()
                .map_err(Error::usage)?;
            admin::purge(paths, runner, &app, serial.as_ref(), out)?;
            Ok(0)
        }
        "set-hash" => {
            let hash = admin::parse_hash_arg(&one_argument(rest)?)?;
            admin::set_hash(paths, runner, &hash, out)?;
            Ok(0)
        }
        "stop-tunnel" => {
            no_arguments(rest)?;
            tunnel::stop(paths, runner, out)?;
            Ok(0)
        }
        "storage-release" => {
            no_arguments(rest)?;
            storage::release(paths, runner, out)?;
            Ok(0)
        }
        "system" => {
            let words: Vec<&str> = rest.iter().map(String::as_str).collect();
            let version =
                |word: &str| TailscaleVersion::try_from(word.to_owned()).map_err(Error::usage);
            match words[..] {
                ["status"] => system::status(paths, runner, out)?,
                ["packages"] => ubuntu::list(paths, runner, out)?,
                ["check"] => tailnet::check(paths, runner, &update::Waits::from_env()?)?,
                ["run"] => update::run(paths, runner, &update::Waits::from_env()?)?,
                ["start", to] => update::start(exe, paths, runner, &version(to)?, out)?,
                ["keep", running] => tailscale::keep(paths, runner, &version(running)?, out)?,
                _ => return Err(Error::usage(USAGE)),
            }
            Ok(0)
        }
        "move" => {
            let words: Vec<&str> = rest.iter().map(String::as_str).collect();
            let waits = moving::Waits::from_env()?;
            match words[..] {
                ["status"] => moving::status(paths, runner, out)?,
                ["run"] => moving::run(paths, runner, &waits)?,
                ["start", _, _, _, _] => {
                    let volumes = moving::volumes(&words[1..])?;
                    moving::start(exe, paths, runner, &waits, volumes, out)?
                }
                _ => return Err(Error::usage(USAGE)),
            }
            Ok(0)
        }
        "put-private" => {
            tunnel::put_private(Path::new(&one_argument(rest)?), input)?;
            Ok(0)
        }
        _ => Err(Error::usage(USAGE)),
    }
}

fn no_arguments(args: &[String]) -> Result<()> {
    let spec = Spec {
        flags: &[],
        valued: &[],
        positionals: 0..=0,
    };
    cli::parse(&spec, args.iter().cloned()).map(drop)
}

fn one_argument(args: &[String]) -> Result<String> {
    let spec = Spec {
        flags: &[],
        valued: &[],
        positionals: 1..=1,
    };
    let mut parsed = cli::parse(&spec, args.iter().cloned())?;
    Ok(parsed.positionals.remove(0))
}

/// Runs the rows in order into the report, stopping at the first that fails.
pub fn run_rows(ctx: &Ctx, phases: &[Phase], applying: bool, report: &mut Report) -> bool {
    phases.iter().all(|phase| {
        report.run(phase.name, |r| {
            if applying {
                (phase.apply)(ctx, r)
            } else {
                (phase.plan)(ctx, r)
            }
        })
    })
}

fn plan(ctx: &Ctx, phases: &[Phase], out: &mut impl Write) -> Result<i32> {
    let mut report = Report::default();
    let _ = report.run("platform", |r| platform::plan(ctx, r))
        && run_rows(ctx, phases, false, &mut report);
    report.print(out)
}

fn apply(ctx: &Ctx, phases: &[Phase], out: &mut impl Write) -> Result<i32> {
    let mut report = Report::default();
    let root = require_root(ctx.runner, "apply");
    let _ = report.run("platform", |r| {
        root.clone()?;
        platform::apply(ctx, r)
    }) && run_rows(ctx, phases, true, &mut report)
        // Last, so that an app the phases just made has its secrets fetched by the unit.
        && report.run("platform", |r| {
            platform::fetch_secrets(ctx, r)
        });
    // A failed run is compacted too, so that the file keeps only what a rerun must finish.
    if root.is_ok() {
        report.run("journal", |_| Journal::new(ctx.paths.journal()).compact());
    }
    report.print(out)
}
