//! The tools every app user shares: the `drydock-app` profile (podman), the container registry
//! files, the AppArmor profile that lets podman make a user namespace, and the environment
//! file that puts the profile on PATH. Built from the staged tree.

use std::fs;
use std::path::PathBuf;

use super::journal::Journal;
use super::{Ctx, Report};
use drydock_core::error::{Error, Result};
use drydock_core::files;
use drydock_core::paths::{APP_PROFILE, Paths};
use drydock_core::process::{Cmd, Program};
use drydock_core::types::CommitSha;

/// What Ubuntu's `unprivileged_userns` profile would otherwise confine Nix's podman to, which
/// cannot run a container: the same pattern covers its `.podman-wrapped` binary, and the
/// helpers (conmon, crun, netavark, pasta) need nothing.
const APPARMOR_PROFILE: &str = "abi <abi/5.0>,
include <tunables/global>
profile drydock-podman /nix/store/*-podman-*/bin/{podman,.podman-wrapped} flags=(unconfined) {
  userns,
  @{exec_path} mr,
}
";

/// The journal's name for an environment file that the user managers have not read yet.
const ENVIRONMENT_RELOAD: &str = "environment-reload";

/// The tools are due when anything they are made of is missing, or the staged commit is not
/// the one they were built from, or, where AppArmor is, its profile is missing or differs, or
/// the environment file of an older drydock is there or a reload for the new one is left open.
pub fn due(paths: &Paths, built_from: &CommitSha, staged: &CommitSha) -> Result<bool> {
    let unread = Journal::new(paths.journal())
        .open_steps()?
        .contains(ENVIRONMENT_RELOAD);
    Ok(unread
        || paths.old_environment_d().exists()
        || built_from != staged
        || [
            paths.app_profile(),
            paths.containers_dir().join("registries.conf"),
            paths.containers_dir().join("policy.json"),
            paths.environment_d(),
        ]
        .iter()
        .any(|file| !file.exists())
        || (has_apparmor(paths)
            && fs::read_to_string(paths.apparmor_profile()).ok().as_deref()
                != Some(APPARMOR_PROFILE)))
}

pub fn has_apparmor(paths: &Paths) -> bool {
    paths.apparmor_dir().is_dir()
}

fn build(ctx: &Ctx, attribute: &str, args: &[&str], profile: Option<PathBuf>) -> Result<Vec<u8>> {
    let flake = format!("path:{}#{attribute}", ctx.stage.join("tree").display());
    let mut cmd = Cmd::new(Program::Nix).arg("build").args(args);
    if let Some(profile) = profile {
        cmd = cmd.arg("--profile").arg(profile);
    }
    let failed = || Error::failure(format!("tools: building {attribute} failed"));
    let output = ctx.runner.run(cmd.arg(flake)).map_err(|_| failed())?;
    if output.status != 0 {
        return Err(failed());
    }
    Ok(output.stdout)
}

pub fn install(ctx: &Ctx, report: &mut Report) -> Result<()> {
    build(ctx, "drydock-app", &[], Some(ctx.paths.app_profile()))?;
    let printed = build(
        ctx,
        "drydock-containers",
        &["--no-link", "--print-out-paths"],
        None,
    )?;
    let out = PathBuf::from(String::from_utf8_lossy(&printed).trim());
    for name in ["registries.conf", "policy.json"] {
        let from = out.join(name);
        let text = fs::read(&from)
            .map_err(|e| Error::failure(format!("tools: cannot read {}: {e}", from.display())))?;
        files::write_atomic(&ctx.paths.containers_dir().join(name), &text, 0o644, 0o755)?;
    }
    set_environment(ctx, report)?;
    if has_apparmor(ctx.paths) {
        load_apparmor(ctx)?;
    }
    Ok(())
}

/// Writes the file that puts the profile on the PATH of every user's systemd, takes an older
/// drydock's away and has the managers that run read it. They are reloaded, never restarted, so
/// what they run goes on, and a unit started from then on has the new PATH.
fn set_environment(ctx: &Ctx, report: &mut Report) -> Result<()> {
    let path = ctx.paths.environment_d();
    let old = ctx.paths.old_environment_d();
    // $PATH is for systemd to expand.
    let text = format!("PATH={APP_PROFILE}/bin:$PATH\n");
    let journal = Journal::new(ctx.paths.journal());
    if files::read_optional(&path)?.as_ref() == Some(&text)
        && !old.exists()
        && !journal.open_steps()?.contains(ENVIRONMENT_RELOAD)
    {
        return Ok(());
    }
    journal.start(ENVIRONMENT_RELOAD)?;
    files::write_atomic(&path, text.as_bytes(), 0o644, 0o755)?;
    files::remove_optional(&old)?;
    if reload_user_managers(ctx) {
        journal.done(ENVIRONMENT_RELOAD)?;
    } else {
        report.note("could not reload the systemd of the users");
    }
    Ok(())
}

/// Reloads every user manager that runs, and says whether that worked. A manager that does not
/// run reads the file when it starts.
fn reload_user_managers(ctx: &Ctx) -> bool {
    let list = Cmd::new(Program::Systemctl).args([
        "list-units",
        "--plain",
        "--no-legend",
        "--state=active,reloading",
        "user@*.service",
    ]);
    let listed = match ctx.runner.run(list) {
        Ok(output) if output.status == 0 => String::from_utf8_lossy(&output.stdout).into_owned(),
        _ => return false,
    };
    let managers: Vec<&str> = listed
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    if managers.is_empty() {
        return true;
    }
    let reload = Cmd::new(Program::Systemctl).arg("reload").args(managers);
    ctx.runner
        .run(reload)
        .is_ok_and(|output| output.status == 0)
}

/// Writes the profile and loads it. A profile that did not load is removed, so the next run
/// writes and loads it again.
fn load_apparmor(ctx: &Ctx) -> Result<()> {
    let path = ctx.paths.apparmor_profile();
    files::write_atomic(&path, APPARMOR_PROFILE.as_bytes(), 0o644, 0o755)?;
    let load = Cmd::new(Program::ApparmorParser).arg("-r").arg(&path);
    if ctx.runner.run(load).is_ok_and(|output| output.status == 0) {
        return Ok(());
    }
    files::remove_optional(&path)?;
    Err(Error::failure(
        "tools: apparmor_parser could not load drydock-podman",
    ))
}
