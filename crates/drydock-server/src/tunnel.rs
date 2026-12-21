//! The tunnel: its run token, which only `drydock` may hold, and the unit that runs it.
//!
//! Root writes nothing under `drydock`'s home. The token is written by `drydock` itself (`runuser`
//! runs this program's `put-private`), the unit is installed root-owned under
//! `/etc/systemd/user`, and `systemctl --user` runs as `drydock`. The token travels on standard
//! input only. The tunnel restarts only when cloudflared's resolved path or the unit's text
//! differ from what was last applied, because a restart drops every public route meanwhile.

use std::fs::{self, Permissions};
use std::io::{BufRead, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::accounts::Accounts;
use super::journal::Journal;
use super::{Ctx, Report, platform, require_root, say, secret_of};
use drydock_core::error::{Error, Result};
use drydock_core::files;
use drydock_core::paths::{PLATFORM_USER, Paths};
use drydock_core::process::{Cmd, Program, Runner, Secret};
use drydock_core::request::Did;
use drydock_core::state::State;

const UNIT: &str = "drydock-tunnel.service";
// The journal's name for the stop, so a stop that died is finished by the next one.
const STOP_STEP: &str = "tunnel-stop";
// Where the stage holds the unit, beside the other files of the tree.
const STAGED_UNIT: &str = "tree/units/drydock-tunnel.service";
const NO_TOKEN_NOTE: &str =
    "tunnel: no run token placed and the request carries none, so the tunnel is left alone";

#[derive(PartialEq)]
enum Change {
    /// The run token is not there: the Mac places it, and nothing else is done before.
    Token,
    Install(String),
    Enable,
    /// With the marker to write once the restart has succeeded.
    Restart(String),
}

impl Change {
    fn step(&self) -> (&'static str, Did) {
        match self {
            Change::Token => ("tunnel-token", Did::Created),
            Change::Install(_) => ("tunnel-unit", Did::Changed),
            Change::Enable => ("tunnel-enable", Did::Changed),
            Change::Restart(_) => ("tunnel-restart", Did::Changed),
        }
    }
}

fn as_drydock() -> Cmd {
    Cmd::new(Program::Runuser).args(["-u", PLATFORM_USER, "--"])
}

// What `drydock` is asked, as a text that says its answer: a `runuser` that fails itself (no such
// account, not run by root) exits 1 as `test` does, but prints nothing.
const HOLDS: &str = r#"if test "$1" "$2"; then echo yes; else echo no; fi"#;
// The resolved path of cloudflared in the profile, printed only when `drydock` can run it.
const RESOLVE: &str = r#"test -x "$1" && readlink -f "$1""#;

fn as_drydock_sh(script: &str) -> Cmd {
    as_drydock().args(["sh", "-c", script, "sh"])
}

// Whether `test <flag> <path>` holds as `drydock`.
fn holds(runner: &Runner, flag: &str, path: &Path) -> Result<bool> {
    let output = runner.run(as_drydock_sh(HOLDS).arg(flag).arg(path))?;
    match (output.status, output.stdout.trim_ascii()) {
        (0, b"yes") => Ok(true),
        (0, b"no") => Ok(false),
        _ => Err(Error::failure("cannot run a check as drydock")),
    }
}

fn token_placed(ctx: &Ctx) -> Result<bool> {
    holds(ctx.runner, "-e", &ctx.paths.tunnel_token())
}

// Resolved as `drydock`, whose link it is, so root follows nothing `drydock` controls.
fn resolved_cloudflared(ctx: &Ctx) -> Result<String> {
    let link = ctx
        .paths
        .drydock_home()
        .join(".nix-profile/bin/cloudflared");
    let output = ctx.runner.run(as_drydock_sh(RESOLVE).arg(link))?;
    let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if output.status == 0 && !path.is_empty() {
        Ok(path)
    } else {
        Err(Error::failure("the profile has no cloudflared"))
    }
}

/// `profile_due`: the platform is about to switch the profile, so the cloudflared in it now
/// says nothing about the one that will run, and the restart is due whatever the marker says.
fn changes(ctx: &Ctx, profile_due: bool) -> Result<Vec<Change>> {
    if !token_placed(ctx)? {
        return Ok(vec![Change::Token]);
    }
    unit_changes(ctx, profile_due)
}

// What the unit needs once the run token is in place.
fn unit_changes(ctx: &Ctx, profile_due: bool) -> Result<Vec<Change>> {
    let paths = ctx.paths;
    let staged = ctx.stage.join(STAGED_UNIT);
    let unit = files::read_optional(&staged)?
        .ok_or_else(|| Error::failure(format!("{} not found", staged.display())))?;
    let cloudflared = if profile_due {
        None
    } else {
        Some(resolved_cloudflared(ctx)?)
    };
    let marker = format!("{}\n{unit}", cloudflared.as_deref().unwrap_or_default());
    let mut list = Vec::new();
    if files::read_optional(&paths.tunnel_unit())?.as_deref() != Some(unit.as_str()) {
        list.push(Change::Install(unit));
    }
    if !holds(ctx.runner, "-L", &enabled_link(paths))? {
        list.push(Change::Enable);
    }
    let applied = State::load(&paths.state_file())?.and_then(|s| s.tunnel_applied);
    if profile_due || applied.as_deref() != Some(marker.as_str()) {
        list.push(Change::Restart(marker));
    }
    Ok(list)
}

/// What apply will report: when the token is not placed yet, the placing and then what a
/// server with the token would do, but only when the request carries the token. Otherwise
/// the tunnel is left alone, which a note says.
pub fn plan(ctx: &Ctx, report: &mut Report) -> Result<()> {
    let profile_due = platform::profile_due(ctx)?;
    let mut list = changes(ctx, profile_due)?;
    if list == [Change::Token] {
        if ctx.request.tunnel_token.is_none() {
            report.note(NO_TOKEN_NOTE);
            return Ok(());
        }
        report.step("tunnel-token", Did::Created);
        list = unit_changes(ctx, profile_due)?;
    }
    for change in &list {
        let (step, did) = change.step();
        report.step(step, did);
    }
    Ok(())
}

// Where `systemctl --user enable` links the unit for `drydock`.
fn enabled_link(paths: &Paths) -> PathBuf {
    paths
        .drydock_home()
        .join(".config/systemd/user/default.target.wants")
        .join(UNIT)
}

// The exit status of `systemctl --user` as `drydock`, with the runtime folder of its user manager,
// which `runuser` does not set.
fn systemctl_status(paths: &Paths, runner: &Runner, uid: u32, args: &[&str]) -> Result<i32> {
    let cmd = as_drydock()
        .arg("env")
        .arg(format!("HOME={}", paths.drydock_home().display()))
        .arg(format!("XDG_RUNTIME_DIR=/run/user/{uid}"))
        .args(["systemctl", "--user"])
        .args(args);
    Ok(runner.run(cmd)?.status)
}

fn systemctl(paths: &Paths, runner: &Runner, uid: u32, args: &[&str]) -> Result<()> {
    match systemctl_status(paths, runner, uid, args)? {
        0 => Ok(()),
        status => Err(Error::failure(format!(
            "systemctl {} failed (exit {status})",
            args[0]
        ))),
    }
}

// The memo goes into the state the users phase made, which runs before this phase in every
// run: a server with no state is an error here, and never a second state made by hand, which
// would record a vault the users phase must still report.
fn remember(ctx: &Ctx, marker: &str) -> Result<()> {
    let path = ctx.paths.state_file();
    let mut state = State::load(&path)?.ok_or_else(|| {
        Error::failure(format!(
            "{} not found: the users phase makes the state",
            path.display()
        ))
    })?;
    state.tunnel_applied = Some(marker.to_owned());
    state.save(&path)
}

/// Makes the unit installed, enabled and running the current cloudflared, doing only what is
/// due and reporting each step once it is done. The run token is placed first when it is due
/// and the request has it; with neither, the tunnel is left alone. The marker is written
/// last, so a step that fails is repeated by the next run.
pub fn apply(ctx: &Ctx, report: &mut Report) -> Result<()> {
    require_root(ctx.runner, "apply")?;
    let mut list = changes(ctx, false)?;
    if list == [Change::Token] {
        let Some(token) = secret_of(ctx.request.tunnel_token.as_ref())? else {
            report.note(NO_TOKEN_NOTE);
            return Ok(());
        };
        place_token(ctx, ctx.exe, token, report)?;
        list = changes(ctx, false)?;
    }
    if list.is_empty() || list == [Change::Token] {
        return Ok(());
    }
    let uid = Accounts::load(&ctx.paths.passwd())?
        .uid_of(PLATFORM_USER)
        .ok_or_else(|| Error::failure(format!("the server has no {PLATFORM_USER} account")))?;
    if let Some(Change::Install(unit)) = list.first() {
        files::write_atomic(&ctx.paths.tunnel_unit(), unit.as_bytes(), 0o644, 0o755)?;
        report.step("tunnel-unit", Did::Changed);
    }
    systemctl(ctx.paths, ctx.runner, uid, &["daemon-reload"])?;
    for change in &list {
        match change {
            Change::Enable => systemctl(ctx.paths, ctx.runner, uid, &["enable", UNIT])?,
            Change::Restart(marker) => {
                systemctl(ctx.paths, ctx.runner, uid, &["restart", UNIT])?;
                remember(ctx, marker)?;
            }
            Change::Token | Change::Install(_) => continue,
        }
        let (step, did) = change.step();
        report.step(step, did);
    }
    Ok(())
}

/// Stops and disables the tunnel and removes its run token, so that Cloudflare sees no
/// connection and a later `apply` with a token starts it again. Prints `tunnel stopped`, or
/// `tunnel: already stopped` when there was nothing to do. The journal holds the step, so a stop
/// that died is finished by the next.
pub fn stop(paths: &Paths, runner: &Runner, out: &mut dyn Write) -> Result<()> {
    require_root(runner, "stop-tunnel")?;
    let uid = Accounts::load(&paths.passwd())?
        .uid_of(PLATFORM_USER)
        .ok_or_else(|| Error::failure(format!("the server has no {PLATFORM_USER} account")))?;
    let enabled = holds(runner, "-L", &enabled_link(paths))?;
    let running = systemctl_status(paths, runner, uid, &["is-active", "--quiet", UNIT])? == 0;
    let token = paths.tunnel_token();
    let placed = holds(runner, "-e", &token)?;
    let journal = Journal::new(paths.journal());
    if !(enabled || running || placed || journal.open_steps()?.contains(STOP_STEP)) {
        return say(out, "tunnel: already stopped");
    }
    journal.start(STOP_STEP)?;
    // Before the unit is touched, so that a stop cut short anywhere still leaves a state in which
    // the next apply that places the token starts the tunnel instead of only enabling it.
    if let Some(mut state) = State::load(&paths.state_file())?
        && state.tunnel_applied.take().is_some()
    {
        state.save(&paths.state_file())?;
    }
    if enabled || running {
        systemctl(paths, runner, uid, &["disable", "--now", UNIT])?;
    }
    if placed
        && runner
            .run(as_drydock().args(["rm", "-f"]).arg(&token))?
            .status
            != 0
    {
        return Err(Error::failure("the tunnel token could not be removed"));
    }
    journal.done(STOP_STEP)?;
    say(out, "tunnel stopped")
}

/// Places the run token for `drydock` when it has none, and reports `tunnel-token`. The token
/// reaches `drydock`'s file on the standard input of `<exe> put-private`, never in an argument
/// or the environment. A token that is already placed is left alone.
pub fn place_token(ctx: &Ctx, exe: &Path, token: Secret, report: &mut Report) -> Result<()> {
    if token_placed(ctx)? {
        return Ok(());
    }
    let put = as_drydock()
        .arg(exe)
        .arg("put-private")
        .arg(ctx.paths.tunnel_token())
        .stdin_secret(token);
    match ctx.runner.run(put)?.status {
        0 => {
            report.step("tunnel-token", Did::Created);
            Ok(())
        }
        status => Err(report.stop(
            "tunnel-token",
            format!("placing the tunnel token failed (exit {status})"),
        )),
    }
}

/// `drydock-server put-private <path>`, run as `drydock`: standard input, one token line, becomes
/// the file at `path`, 0600 in a 0700 folder, by rename.
pub fn put_private(path: &Path, input: &mut impl BufRead) -> Result<()> {
    let token =
        Secret::read_line(input)?.ok_or_else(|| Error::failure("no token on standard input"))?;
    token.write_private(path)?;
    // A folder that already existed keeps its mode when the file is written into it.
    let dir = path
        .parent()
        .ok_or_else(|| Error::failure("not a file path"))?;
    fs::set_permissions(dir, Permissions::from_mode(0o700))
        .map_err(|e| Error::failure(format!("cannot restrict {}: {e}", dir.display())))
}
