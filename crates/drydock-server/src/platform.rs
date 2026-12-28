//! The platform part of an apply: the bundle, the link that keeps the tool, the Home Manager
//! profile and the secrets unit, and at the end of the run the start of that unit.
//!
//! Everything under `drydock`'s home is read and written *as* `drydock`, by `runuser` running a
//! fixed `sh` text that is given its paths as arguments, so root never follows a path that
//! `drydock` controls.

use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use crate::{Ctx, Report, bundle, secrets};
use drydock_core::error::{Error, Result};
use drydock_core::paths::{EXIT_SECRETS_FAILED, EXIT_WAITING, PLATFORM_USER, Paths};
use drydock_core::process::{Cmd, Output, Program};
use drydock_core::request::Did;
use drydock_core::types::CommitSha;

// The unit's name in `drydock`'s unit folder; `bundle::UNIT_FILE` is the file it links to.
const UNIT_NAME: &str = "drydock-secrets.service";

// What a failed `setup.sh` leaves in the error: its last lines of standard error, within a size.
const SETUP_STDERR_LINES: usize = 20;
const SETUP_STDERR_BYTES: usize = 2000;

// The texts `drydock` runs. None holds a single quote; each takes its paths as arguments.
const READ: &str = r#"head -c 4096 "$1""#;
const TEST: &str = r#"test "$1" "$2""#;
const UNIT_ENABLED: &str = r#"[ "$(readlink "$1")" = "$2" ] && [ -e "$3" ]"#;
// Standard input after `$2` becomes the file `$1`, which is 0600 in a 0700 folder; a `$3` is
// removed first.
pub(crate) const WRITE: &str = r#"set -e; umask 077; [ $# -lt 3 ] || rm -f "$3"; d=$(dirname "$1"); mkdir -p "$d"; chmod 700 "$d"; t=$(mktemp "$d/.tmp.XXXXXX"); printf %s "$2" >"$t"; cat >>"$t"; mv "$t" "$1""#;
// `$1` is drydock's home; the rest is `systemctl --user`'s arguments.
const SYSTEMCTL: &str =
    r#"export HOME=$1 XDG_RUNTIME_DIR=/run/user/$(id -u); shift; exec systemctl --user "$@""#;

pub(crate) fn as_drydock(script: &'static str, args: &[&Path]) -> Cmd {
    Cmd::new(Program::Runuser)
        .args(["-u", PLATFORM_USER, "--", "sh", "-c", script, "sh"])
        .args(args)
}

// What `drydock` has at `path`, at most 4096 bytes; `None` when it cannot read it.
fn read(ctx: &Ctx, path: &Path) -> Result<Option<String>> {
    let output = ctx.runner.run(as_drydock(READ, &[path]))?;
    Ok((output.status == 0).then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned()))
}

// Whether a check run as `drydock` succeeds: status 0 is yes, 1 is no, anything else (`runuser`
// itself failing) is an error.
pub(crate) fn holds(ctx: &Ctx, cmd: Cmd) -> Result<bool> {
    match ctx.runner.run(cmd)?.status {
        0 => Ok(true),
        1 => Ok(false),
        _ => Err(Error::failure("cannot run a check as drydock")),
    }
}

pub(crate) fn test(ctx: &Ctx, flag: &str, path: &Path) -> Result<bool> {
    holds(ctx, as_drydock(TEST, &[Path::new(flag), path]))
}

// Runs `cmd`; a failure says what was being done and its status, never why.
pub(crate) fn must(ctx: &Ctx, cmd: Cmd, what: &str) -> Result<()> {
    match ctx.runner.run(cmd)?.status {
        0 => Ok(()),
        status => Err(Error::failure(format!("{what} failed (exit {status})"))),
    }
}

// Writes the file at `path`, which is `prefix` and then the standard input of the command.
fn put(path: &Path, prefix: &str) -> Cmd {
    as_drydock(WRITE, &[path, Path::new(prefix)])
}

fn systemctl(ctx: &Ctx, args: &[&Path]) -> Result<()> {
    let home = ctx.paths.drydock_home();
    let args = [&[home.as_path()], args].concat();
    must(ctx, as_drydock(SYSTEMCTL, &args), "systemctl")
}

fn profile_bin(paths: &Paths) -> PathBuf {
    paths.drydock_home().join(".nix-profile/bin")
}

// A command run as `drydock` with the variables the profile switch and the tool need. The
// profile comes first on the path so that its programs are the ones found.
fn drydock_env(paths: &Paths) -> Cmd {
    let nix = paths.nix_bin();
    let path = format!(
        "{}:{}:/usr/bin:/bin",
        profile_bin(paths).display(),
        nix.parent().unwrap_or(&nix).display()
    );
    Cmd::new(Program::Runuser)
        .args(["-u", PLATFORM_USER, "--", "env"])
        .arg(format!("HOME={}", paths.drydock_home().display()))
        .arg(format!("USER={PLATFORM_USER}"))
        .arg(format!("LOGNAME={PLATFORM_USER}"))
        .arg(format!("PATH={path}"))
}

fn stage_commit(ctx: &Ctx) -> Result<CommitSha> {
    let text = fs::read_to_string(ctx.stage.join("COMMIT"))
        .map_err(|_| Error::failure("the stage has no COMMIT"))?;
    CommitSha::try_from(text.trim_end().to_owned()).map_err(Error::failure)
}

// The tool's own folder in the Nix store: the one above the `bin` this program runs from.
pub(crate) fn tool_path<'a>(paths: &Paths, exe: &'a Path) -> Result<&'a Path> {
    let store = paths.nix_store();
    let tool = exe.parent().and_then(Path::parent);
    tool.filter(|tool| tool.parent() == Some(store.as_path()))
        .ok_or_else(|| {
            Error::failure(format!(
                "{} is not in the Nix store, so it cannot be kept there",
                exe.display()
            ))
        })
}

struct Due {
    bundle: bool,
    tool: bool,
    profile: bool,
    units: bool,
}

/// Whether the profile step is due: the commit the profile was last switched for is not the
/// staged one, or the profile has no `op`.
fn profile_due_for(ctx: &Ctx, commit: &CommitSha) -> Result<bool> {
    let applied = read(ctx, &ctx.paths.applied_commit())?;
    Ok(applied.as_deref() != Some(commit.as_str())
        || !test(ctx, "-x", &profile_bin(ctx.paths).join("op"))?)
}

/// `profile_due_for` the staged commit, for a phase that plans against the profile.
pub fn profile_due(ctx: &Ctx) -> Result<bool> {
    profile_due_for(ctx, &stage_commit(ctx)?)
}

fn find_due(ctx: &Ctx, commit: &CommitSha) -> Result<Due> {
    let paths = ctx.paths;
    let tool = tool_path(paths, ctx.exe)?;
    let linked = |link: PathBuf| fs::read_link(link).is_ok_and(|target| target == tool);
    let unit_dir = paths.drydock_home().join(".config/systemd/user");
    let enabled = holds(
        ctx,
        as_drydock(
            UNIT_ENABLED,
            &[
                &unit_dir.join(UNIT_NAME),
                &paths.bundle_dir().join(bundle::UNIT_FILE),
                &unit_dir.join("default.target.wants").join(UNIT_NAME),
            ],
        ),
    )?;
    let bundle = !bundle::is_current(&paths.bundle_dir(), commit);
    Ok(Due {
        bundle,
        tool: !(linked(paths.tool_link()) && linked(paths.gcroot_link())),
        profile: profile_due_for(ctx, commit)?,
        // A new bundle may carry a changed unit file, which the user manager must reload.
        units: bundle || !enabled,
    })
}

/// The steps that are due, in the order they run, with the `did` an apply would report.
pub fn plan(ctx: &Ctx, report: &mut Report) -> Result<()> {
    let due = find_due(ctx, &stage_commit(ctx)?)?;
    let steps = [
        (due.bundle, "bundle", Did::Changed),
        (due.tool, "tool", Did::Changed),
        (due.profile, "profile", Did::Changed),
        (due.units, "units", Did::Changed),
    ];
    for (due, step, did) in steps {
        if due {
            report.step(step, did);
        }
    }
    Ok(())
}

// Links the tool's store folder twice: at `TOOL_LINK`, the path the unit runs, and in
// Nix's `gcroots` folder, which is what makes it a garbage-collector root: a link there
// that points into the store keeps its target, while one outside `gcroots` keeps nothing.
// The root goes first, so the path the unit runs never points at a folder nothing keeps.
fn link_tool(ctx: &Ctx) -> Result<()> {
    let tool = tool_path(ctx.paths, ctx.exe)?;
    for link in [ctx.paths.gcroot_link(), ctx.paths.tool_link()] {
        point(&link, tool).map_err(|e| Error::failure(format!("cannot link the tool: {e}")))?;
    }
    Ok(())
}

// Makes `link` point at `target` by renaming a new link over it, so the link is never
// missing or half made.
pub(crate) fn point(link: &Path, target: &Path) -> io::Result<()> {
    let new = link.with_extension("new");
    let _ = fs::remove_file(&new);
    symlink(target, &new)?;
    fs::rename(&new, link)
}

// A failed child's status and the end of what it said on standard error. `setup.sh`, the one
// child run here, has no secret in its environment or its messages.
fn failed(what: &str, output: &Output) -> Error {
    let stderr = &output.stderr[output.stderr.len().saturating_sub(SETUP_STDERR_BYTES)..];
    let text = String::from_utf8_lossy(stderr);
    let lines: Vec<&str> = text.trim().lines().collect();
    let tail = lines[lines.len().saturating_sub(SETUP_STDERR_LINES)..].join("\n");
    let failed = format!("{what} failed (exit {})", output.status);
    Error::failure(if tail.is_empty() {
        failed
    } else {
        format!("{failed}\n{tail}")
    })
}

// Runs the bundle's `setup.sh`.
fn run_setup(ctx: &Ctx) -> Result<()> {
    let setup = ctx.paths.bundle_dir().join(bundle::SETUP);
    let output = ctx.runner.run(drydock_env(ctx.paths).arg(setup))?;
    if output.status == 0 {
        return Ok(());
    }
    Err(failed("setup.sh", &output))
}

// Switches the profile, then holds `drydock` to having `op` in it, then writes the marker, so
// that a failed switch leaves the profile due.
fn switch_profile(ctx: &Ctx, commit: &CommitSha) -> Result<()> {
    let paths = ctx.paths;
    run_setup(ctx)?;
    if !test(ctx, "-x", &profile_bin(paths).join("op"))? {
        return Err(Error::failure("the profile has no op"));
    }
    let marker = put(&paths.applied_commit(), "").stdin_bytes(format!("{commit}\n").into_bytes());
    must(ctx, marker, "writing the marker")
}

fn enable_unit(ctx: &Ctx) -> Result<()> {
    let unit = ctx.paths.bundle_dir().join(bundle::UNIT_FILE);
    systemctl(ctx, &[Path::new("daemon-reload")])?;
    systemctl(ctx, &[Path::new("enable"), &unit])
}

/// Has the secrets unit fetch the secrets of each app that has none, and waits for it. An app
/// whose secrets do not come is a note, so that it holds up no other app: the unit goes on trying
/// by itself. An app without a token is left out: the unit could do nothing for it.
pub fn fetch_secrets(ctx: &Ctx, report: &mut Report) -> Result<()> {
    let mut due = Vec::new();
    for app in secrets::missing(ctx.paths)? {
        if test(ctx, "-e", &ctx.paths.app_token(&app))? {
            due.push(app);
        }
    }
    if due.is_empty() {
        return Ok(());
    }
    let home = ctx.paths.drydock_home();
    let ctl = |args: &[&str]| {
        let args: Vec<&Path> = [home.as_path()]
            .into_iter()
            .chain(args.iter().map(Path::new))
            .collect();
        ctx.runner.run(as_drydock(SYSTEMCTL, &args))
    };
    if ctl(&["start", UNIT_NAME])?.status == 0 {
        return Ok(());
    }
    let shown = ctl(&["show", "-p", "ExecMainStatus", "--value", UNIT_NAME])?;
    let status = String::from_utf8_lossy(&shown.stdout);
    let then = match status.trim().parse::<i32>() {
        Ok(EXIT_WAITING) => "the server tries again every 10 minutes",
        // The program's own failure that waiting does not cure.
        Ok(EXIT_SECRETS_FAILED) => "the server does not try again by itself",
        _ => return Err(report.stop("secrets", format!("systemctl start {UNIT_NAME} failed"))),
    };
    let missing = secrets::missing(ctx.paths)?;
    for app in due.iter().filter(|app| missing.contains(app)) {
        report.note(format!(
            "{app}: its secrets could not be read from 1Password; {then}, and `drydock app secrets` for this app says why"
        ));
    }
    Ok(())
}

/// Each step that is due runs in the order
/// of `plan` and is reported once it is done.
pub fn apply(ctx: &Ctx, report: &mut Report) -> Result<()> {
    let commit = stage_commit(ctx)?;
    let due = find_due(ctx, &commit)?;
    let paths = ctx.paths;
    if due.bundle {
        bundle::install(&ctx.stage.join("tree"), &commit, &paths.bundle_dir())?;
        report.step("bundle", Did::Changed);
    }
    if due.tool {
        link_tool(ctx)?;
        report.step("tool", Did::Changed);
    }
    if due.profile {
        switch_profile(ctx, &commit)?;
        report.step("profile", Did::Changed);
    }
    if due.units {
        enable_unit(ctx)?;
        report.step("units", Did::Changed);
    }
    Ok(())
}
