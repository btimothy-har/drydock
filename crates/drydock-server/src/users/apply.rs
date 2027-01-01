//! Making the changes of the plan, reporting each one when it is done.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use super::super::accounts::sub_range;
use super::super::journal::Journal;
use super::super::services::service_set;
use super::super::{Ctx, Report, require_root, tools};
use super::plan::{Change, Observed, Verb, changes, observe, zero_commit};
use super::{MANAGER_RELOAD, key_text, manager_text, sshd_text, tmpfiles_text, tries_text, user};
use drydock_core::error::{Error, Result};
use drydock_core::files;
use drydock_core::process::{Cmd, Program};
use drydock_core::request::DoneStep;
use drydock_core::state::{State, StateApp, StateVersion};
use drydock_core::types::{AppName, Uid};

const NOLOGIN: &str = "/usr/sbin/nologin";

/// Runs a program that must succeed; `message` is the failure when it does not.
fn must(ctx: &Ctx, cmd: Cmd, message: &str) -> Result<()> {
    match ctx.runner.run(cmd) {
        Ok(output) if output.status == 0 => Ok(()),
        _ => Err(Error::failure(message)),
    }
}

/// Runs a program whose failure only deserves a note; says whether it succeeded.
fn should(ctx: &Ctx, report: &mut Report, cmd: Cmd, note: String) -> bool {
    let done = matches!(ctx.runner.run(cmd), Ok(output) if output.status == 0);
    if !done {
        report.note(note);
    }
    done
}

fn linger(ctx: &Ctx, report: &mut Report, verb: &str, name: &str, note: &str) {
    let cmd = Cmd::new(Program::Loginctl).arg(verb).arg(name);
    should(ctx, report, cmd, format!("{note} {name}"));
}

/// Writes the account's drop-in, or takes it away, and has systemd read it: it then holds for
/// a manager that already runs, which is left running.
fn set_manager_dropin(
    ctx: &Ctx,
    report: &mut Report,
    uid: Uid,
    text: Option<String>,
) -> Result<()> {
    let journal = Journal::new(ctx.paths.journal());
    journal.start(MANAGER_RELOAD)?;
    let path = ctx.paths.user_manager_dropin(uid);
    match text {
        Some(text) => files::write_atomic(&path, text.as_bytes(), 0o644, 0o755)?,
        None => remove_dropin(&path)?,
    }
    let reload = Cmd::new(Program::Systemctl).arg("daemon-reload");
    if should(ctx, report, reload, "could not reload systemd".to_owned()) {
        journal.done(MANAGER_RELOAD)?;
    }
    Ok(())
}

fn remove_dropin(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(Error::failure(format!(
            "cannot remove {}: {e}",
            path.display()
        ))),
        _ => {
            // Only when empty: a drop-in of the owner's stays.
            if let Some(folder) = path.parent() {
                let _ = std::fs::remove_dir(folder);
            }
            Ok(())
        }
    }
}

fn retire(ctx: &Ctx, report: &mut Report, seen: &Observed, app: &AppName, uid: Uid) -> Result<()> {
    let name = user(app.as_str());
    // Expire the account and empty the key first, so no new login can start while the
    // sessions end.
    if seen.accounts.uid_of(&name).is_some() {
        let cmd = Cmd::new(Program::Usermod)
            .args(["-e", "1", "-s", NOLOGIN])
            .arg(&name);
        must(ctx, cmd, &format!("usermod {name} failed"))?;
    }
    files::write_atomic(&ctx.paths.keys_dir().join(&name), b"", 0o644, 0o755)?;
    linger(
        ctx,
        report,
        "disable-linger",
        &name,
        "could not disable linger for",
    );
    // Waited for, so that the app ends under its own limit: with the drop-in gone, systemd
    // would give a manager that is still stopping Ubuntu's 5 seconds.
    let stopped = seen.accounts.uid_of(&name).is_none() || {
        let service = format!("user@{}.service", u32::from(uid));
        let stop = Cmd::new(Program::Systemctl).args(["stop", &service]);
        should(ctx, report, stop, format!("could not stop {service}"))
    };
    // The account is closed already, so a session that cannot be ended is a note.
    let end = Cmd::new(Program::Loginctl).arg("terminate-user").arg(&name);
    should(
        ctx,
        report,
        end,
        format!("could not end the sessions of {name}"),
    );
    if stopped && ctx.paths.user_manager_dropin(uid).exists() {
        set_manager_dropin(ctx, report, uid, None)?;
    }
    remove_secrets(ctx, app)
}

fn remove_secrets(ctx: &Ctx, app: &AppName) -> Result<()> {
    let folder = ctx.paths.secrets_dir().join(user(app.as_str()));
    match std::fs::remove_dir_all(&folder) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(Error::failure(format!(
            "cannot remove {}: {e}",
            folder.display()
        ))),
        _ => Ok(()),
    }
}

/// An account that was retired is usable again; a no-op for one that never was.
fn reopen(ctx: &Ctx, report: &mut Report, name: &str) -> Result<()> {
    let cmd = Cmd::new(Program::Usermod)
        .args(["-e", "", "-s", "/bin/bash"])
        .arg(name);
    must(ctx, cmd, &format!("usermod {name} failed"))?;
    linger(
        ctx,
        report,
        "enable-linger",
        name,
        "could not enable linger for",
    );
    Ok(())
}

/// Makes the account's lines in the sub-id files exactly its range: every other line of its is
/// deleted first, so a crash between the commands is finished by the next run.
fn set_ranges(ctx: &Ctx, seen: &Observed, name: &str, uid: Uid) -> Result<()> {
    let (first, last) = sub_range(uid);
    let files = [
        (&seen.subuids, "--del-subuids", "--add-subuids"),
        (&seen.subgids, "--del-subgids", "--add-subgids"),
    ];
    for (ids, del, add) in files {
        let have = ids.ranges_of(name);
        if have == [(first, last)] {
            continue;
        }
        for (f, l) in have {
            let cmd = Cmd::new(Program::Usermod)
                .args([del, &format!("{f}-{l}")])
                .arg(name);
            must(ctx, cmd, &format!("usermod {del} {name} failed"))?;
        }
        let cmd = Cmd::new(Program::Usermod)
            .args([add, &format!("{first}-{last}")])
            .arg(name);
        must(ctx, cmd, &format!("usermod {add} {name} failed"))?;
    }
    Ok(())
}

fn sync_tmpfiles(ctx: &Ctx) -> Result<()> {
    let path = ctx.paths.tmpfiles();
    let want = tmpfiles_text(ctx.request);
    if files::read_optional(&path)?.as_deref() != Some(&want) {
        files::write_atomic(&path, want.as_bytes(), 0o644, 0o755)?;
    }
    // Every time: it is idempotent, and it makes a folder that is missing or has another
    // group right again.
    let cmd = Cmd::new(Program::SystemdTmpfiles)
        .arg("--create")
        .arg(&path);
    must(ctx, cmd, "systemd-tmpfiles failed")
}

pub fn apply(ctx: &Ctx, report: &mut Report) -> Result<()> {
    let first = report.steps.len();
    let done = make(ctx, report);
    if done.is_err() {
        // The folders are made by the last command of the run: when the run ends before it,
        // they are not there.
        let mine = report.steps.split_off(first);
        let made = |step: &DoneStep| step.step.as_str() != "secrets-folder";
        report.steps.extend(mine.into_iter().filter(made));
    }
    done
}

fn make(ctx: &Ctx, report: &mut Report) -> Result<()> {
    require_root(ctx.runner, "apply")?;
    let seen = observe(ctx)?;
    let list = changes(&seen)?;
    if list.contains(&Change::Tools) && !ctx.paths.nix_bin().exists() {
        return Err(Error::failure(format!(
            "tools: {} not found",
            ctx.paths.nix_bin().display()
        )));
    }
    let paths = ctx.paths;
    let mut state = seen.state.clone().unwrap_or_else(|| State {
        version: StateVersion,
        vault: None,
        drydock_commit: zero_commit(),
        cloudflare_hash: None,
        tunnel_applied: None,
        apps: BTreeMap::new(),
    });
    for change in &list {
        match change {
            Change::Tools => tools::install(ctx, report)?,
            Change::Sshd => {
                let journal = Journal::new(paths.journal());
                journal.start("sshd-reload")?;
                files::write_atomic(&paths.sshd_dropin(), sshd_text().as_bytes(), 0o644, 0o755)?;
                let tries = tries_text();
                files::write_atomic(&paths.sshd_tries_dropin(), tries.as_bytes(), 0o644, 0o755)?;
                let reload = Cmd::new(Program::Systemctl).args(["reload", "ssh"]);
                if should(ctx, report, reload, "could not reload sshd".to_owned()) {
                    journal.done("sshd-reload")?;
                }
            }
            Change::Retire(app, uid) => {
                retire(ctx, report, &seen, app, *uid)?;
                if let Some(recorded) = state.apps.get_mut(app) {
                    recorded.retired = true;
                    recorded.environment = None;
                }
                state.save(&paths.state_file())?;
            }
            Change::Unknown(_) | Change::NoApparmor | Change::SecretsFolder(_) => {}
            Change::App {
                verb,
                app,
                uid,
                entry,
            } => {
                let name = user(app.as_str());
                match verb {
                    Verb::Create => {
                        let id = u32::from(*uid).to_string();
                        // No range of useradd's choosing: the app's comes from its uid.
                        let cmd = Cmd::new(Program::Useradd)
                            .args(["-u", &id, "-m", "-K", "HOME_MODE=0700"])
                            .args(["-K", "SUB_UID_COUNT=0", "-K", "SUB_GID_COUNT=0"])
                            .args(["-s", "/bin/bash"])
                            .arg(&name);
                        must(ctx, cmd, &format!("useradd {name} failed"))?;
                        linger(
                            ctx,
                            report,
                            "enable-linger",
                            &name,
                            "could not enable linger for",
                        );
                    }
                    Verb::Adopt | Verb::Restore => reopen(ctx, report, &name)?,
                    Verb::Update => {}
                }
                set_ranges(ctx, &seen, &name, *uid)?;
                let recorded = state.apps.get(app);
                if entry.environment.is_none() && recorded.is_some_and(|r| r.environment.is_some())
                {
                    remove_secrets(ctx, app)?;
                }
                let secrets_item = recorded.and_then(|r| r.secrets_item.clone());
                state.apps.insert(
                    app.clone(),
                    StateApp {
                        uid: *uid,
                        secrets_item,
                        environment: entry.environment.clone(),
                        private: entry.private.clone(),
                        retired: false,
                    },
                );
                state.save(&paths.state_file())?;
                // The app records its routes now, so the Services set for it are done.
                let journal = Journal::new(paths.journal());
                for route in &entry.private {
                    journal.done(&service_set(&route.name))?;
                }
            }
            Change::Manager(_, uid) => {
                set_manager_dropin(ctx, report, *uid, Some(manager_text()))?;
            }
            Change::Key(app) => {
                let key = seen.request.apps[app].login_key.as_str();
                let file = paths.keys_dir().join(user(app.as_str()));
                files::write_atomic(&file, key_text(key).as_bytes(), 0o644, 0o755)?;
            }
            Change::Commit => {
                state.drydock_commit = seen.commit.clone();
                state.save(&paths.state_file())?;
            }
        }
        change.record(report);
    }
    sync_tmpfiles(ctx)
}
