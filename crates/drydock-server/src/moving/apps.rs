//! The apps while their data moves. drydock stops and starts the user manager of each app's
//! account and nothing in it: how an app ends and what starts with the server is said by its own
//! units. What ran in containers is only looked at, to name what does not run again.

use std::fs;
use std::path::Path;

use drydock_core::error::{Error, Result};
use drydock_core::files;
use drydock_core::moving::Container;
use drydock_core::paths::{APP_PROFILE, APP_USER_PREFIX, APPS_STOPPED, Paths};
use drydock_core::process::{Cmd, Program, Runner};
use drydock_core::types::AppName;
use serde_json::Value;

use crate::accounts::Accounts;
use crate::systemctl;

/// The user manager of an app's account.
pub(super) struct Manager {
    pub app: AppName,
    uid: u32,
}

impl Manager {
    fn account(&self) -> String {
        format!("{APP_USER_PREFIX}{}", self.app)
    }

    fn unit(&self) -> String {
        format!("user@{}.service", self.uid)
    }

    fn state(&self, runner: &Runner) -> Result<String> {
        let ask = Cmd::new(Program::Systemctl).args(["is-active", &self.unit()]);
        let out = runner.run(ask)?;
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }

    /// Whether it runs, or starts with the server.
    pub fn is_wanted(&self, paths: &Paths, runner: &Runner) -> Result<bool> {
        Ok(paths.linger(&self.account()).exists() || self.state(runner)? == "active")
    }
}

/// The manager of every app account, a removed app's too.
pub(super) fn managers(paths: &Paths) -> Result<Vec<Manager>> {
    let accounts = Accounts::load(&paths.passwd())?;
    Ok(accounts
        .app_names()
        .into_iter()
        .filter_map(|name| {
            let uid = accounts.uid_of(&format!("{APP_USER_PREFIX}{name}"))?;
            let app = AppName::try_from(name.to_owned()).ok()?;
            Some(Manager { app, uid })
        })
        .collect())
}

/// Stops every app's manager, and keeps a login or anything else from starting one until
/// `let_start` or a restart of the server. It is a condition and not `systemctl mask`, which
/// takes the settings that say how it stops from a manager that runs.
pub(super) fn stop(paths: &Paths, runner: &Runner) -> Result<()> {
    let managers = managers(paths)?;
    for manager in &managers {
        files::write_atomic(
            &paths.manager_condition(manager.uid),
            format!("[Unit]\nConditionPathExists=!{APPS_STOPPED}\n").as_bytes(),
            0o644,
            0o755,
        )?;
    }
    systemctl(runner, &["daemon-reload"])?;
    files::write_atomic(&paths.apps_stopped(), b"", 0o600, 0o700)?;
    if managers.is_empty() {
        return Ok(());
    }
    // One call, so that they stop side by side. How it ends is no answer: a manager killed at
    // its time limit counts as failed and is stopped.
    runner.run(
        Cmd::new(Program::Systemctl)
            .arg("stop")
            .args(managers.iter().map(Manager::unit)),
    )?;
    for manager in &managers {
        let state = manager.state(runner)?;
        if !matches!(state.as_str(), "inactive" | "failed") {
            return Err(Error::failure(format!(
                "the user manager of {} did not stop: it is {state}",
                manager.account()
            )));
        }
    }
    Ok(())
}

/// Starts the managers of `apps`, and lets every other start again.
pub(super) fn let_start(paths: &Paths, runner: &Runner, apps: &[AppName]) -> Result<()> {
    files::remove_optional(&paths.apps_stopped())?;
    let managers = managers(paths)?;
    for manager in &managers {
        let condition = paths.manager_condition(manager.uid);
        files::remove_optional(&condition)?;
        // Only when nothing else is in it.
        if let Some(folder) = condition.parent() {
            let _ = fs::remove_dir(folder);
        }
    }
    systemctl(runner, &["daemon-reload"])?;
    let mut failed = Vec::new();
    for manager in managers.iter().filter(|m| apps.contains(&m.app)) {
        if systemctl(runner, &["start", &manager.unit()]).is_err() {
            failed.push(manager.account());
        }
    }
    if failed.is_empty() {
        return Ok(());
    }
    Err(Error::failure(format!(
        "the user manager did not start of {}",
        failed.join(", ")
    )))
}

/// The containers that run in the apps' accounts. Each account's podman is asked in its own user
/// manager, where nothing of it outlives the manager. After a kill podman still says that a dead
/// container runs, so its process is looked at too. What cannot be asked is left out: it is only
/// for naming.
pub(super) fn containers(paths: &Paths, runner: &Runner, apps: &[AppName]) -> Vec<Container> {
    if !paths.app_profile().join("bin/podman").exists() {
        return Vec::new();
    }
    let mut running = Vec::new();
    for app in apps {
        let ask = Cmd::new(Program::SystemdRun)
            .arg(format!("--machine={APP_USER_PREFIX}{app}@.host"))
            .args(["--user", "--pipe", "--wait", "--quiet", "--collect"])
            .arg(format!("{APP_PROFILE}/bin/podman"))
            .args(["ps", "--format", "json"]);
        let Ok(out) = runner.run(ask) else { continue };
        let listed: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap_or_default();
        running.extend(listed.iter().filter_map(|container| {
            let alive = container["Pid"]
                .as_u64()
                .is_some_and(|pid| pid > 0 && lives(&paths.proc_dir(), pid));
            let name = container["Names"][0].as_str()?;
            alive.then(|| Container {
                app: app.clone(),
                name: name.to_owned(),
            })
        }));
    }
    running
}

fn lives(proc_dir: &Path, pid: u64) -> bool {
    proc_dir.join(pid.to_string()).exists()
}
