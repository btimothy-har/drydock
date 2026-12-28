//! Ubuntu's daily security updates: the package that installs them, the apt settings that turn
//! them on, the two timers that start them and the look at the tailnet that follows them, made sure
//! of on every apply and never left to the image. What cannot be put right is a note, as nothing
//! else of an apply rests on it, and the next apply tries again.

use std::fs;

use crate::tailnet::{DAILY_UNIT, daily_unit};
use crate::{Ctx, Report};
use drydock_core::error::Result;
use drydock_core::files;
use drydock_core::process::{Cmd, Program};
use drydock_core::request::Did;

const STEP: &str = "security-updates";
const PACKAGE: &str = "unattended-upgrades";
/// The first refreshes the package lists, the second installs.
const TIMERS: [&str; 2] = ["apt-daily.timer", "apt-daily-upgrade.timer"];
/// The transient unit that installs the package.
const INSTALL_UNIT: &str = "drydock-security-updates";

/// apt reads its settings in the order of the files' names and keeps the last value, so this
/// file, whose name sorts after every other, decides. It holds for every apt on the server, the
/// daily run's too: a package that brings a new version of a configuration file somebody edited
/// keeps the edited one and asks nothing.
pub const SETTINGS: &str = r#"// Written by drydock: a change made here is undone by its next run.
APT::Periodic::Enable "1";
APT::Periodic::Update-Package-Lists "1";
APT::Periodic::Unattended-Upgrade "1";
Unattended-Upgrade::Allowed-Origins:: "${distro_id}:${distro_codename}-security";
Unattended-Upgrade::Automatic-Reboot "false";
DPkg::Options:: "--force-confold";
"#;

// A list that cannot be refreshed may still name the package, so the install is tried anyway.
const INSTALL: &str = "apt-get -q -o DPkg::Lock::Timeout=600 update; exec apt-get -q -y -o DPkg::Lock::Timeout=600 install unattended-upgrades";

struct Due {
    settings: bool,
    package: bool,
    look: bool,
    timers: Vec<&'static str>,
}

impl Due {
    fn any(&self) -> bool {
        self.settings || self.package || self.look || !self.timers.is_empty()
    }
}

fn succeeds(ctx: &Ctx, cmd: Cmd) -> Result<bool> {
    Ok(ctx.runner.run(cmd)?.status == 0)
}

fn systemctl(args: &[&str]) -> Cmd {
    Cmd::new(Program::Systemctl).args(args)
}

fn find_due(ctx: &Ctx) -> Result<Due> {
    let asked =
        Cmd::new(Program::DpkgQuery).args(["--show", "--showformat=${db:Status-Status}", PACKAGE]);
    let status = ctx.runner.run(asked)?;
    let mut timers = Vec::new();
    // One at a time: asked for two, `is-enabled` says yes when one of them is.
    for timer in TIMERS {
        if !(succeeds(ctx, systemctl(&["is-enabled", "--quiet", timer]))?
            && succeeds(ctx, systemctl(&["is-active", "--quiet", timer]))?)
        {
            timers.push(timer);
        }
    }
    Ok(Due {
        settings: fs::read(ctx.paths.apt_settings()).ok().as_deref() != Some(SETTINGS.as_bytes()),
        look: fs::read(ctx.paths.tailnet_unit()).ok().as_deref() != Some(daily_unit().as_bytes())
            || !succeeds(ctx, systemctl(&["is-enabled", "--quiet", DAILY_UNIT]))?,
        package: status.status != 0 || status.stdout.trim_ascii() != b"installed",
        timers,
    })
}

pub fn plan(ctx: &Ctx, report: &mut Report) -> Result<()> {
    if find_due(ctx)?.any() {
        report.step(STEP, Did::Changed);
    }
    Ok(())
}

/// The package is installed by a unit of its own, so that an apply whose connection drops does
/// not cut dpkg off halfway.
pub fn apply(ctx: &Ctx, report: &mut Report) -> Result<()> {
    let due = find_due(ctx)?;
    if !due.any() {
        return Ok(());
    }
    let mut wrong = Vec::new();
    if due.settings {
        files::write_atomic(&ctx.paths.apt_settings(), SETTINGS.as_bytes(), 0o644, 0o755)?;
    }
    if due.package {
        let install = Cmd::new(Program::SystemdRun)
            .args(["--wait", "--collect", "--quiet"])
            .arg(format!("--unit={INSTALL_UNIT}"))
            .arg("--setenv=DEBIAN_FRONTEND=noninteractive")
            .args(["sh", "-c", INSTALL]);
        if !succeeds(ctx, install)? {
            wrong.push(format!(
                "{PACKAGE} could not be installed (journalctl -u {INSTALL_UNIT} on the server says why)"
            ));
        }
    }
    for timer in due.timers {
        // A masked timer cannot be enabled.
        if !(succeeds(ctx, systemctl(&["unmask", timer]))?
            && succeeds(ctx, systemctl(&["enable", "--now", timer]))?)
        {
            wrong.push(format!("{timer} could not be turned on"));
        }
    }
    let mut looked_after = true;
    if due.look {
        files::write_atomic(
            &ctx.paths.tailnet_unit(),
            daily_unit().as_bytes(),
            0o644,
            0o755,
        )?;
        looked_after = succeeds(ctx, systemctl(&["daemon-reload"]))?
            && succeeds(ctx, systemctl(&["enable", DAILY_UNIT]))?;
    }
    if wrong.is_empty() && looked_after {
        report.step(STEP, Did::Changed);
    }
    if !looked_after {
        report.note(format!(
            "{DAILY_UNIT} could not be turned on: nothing looks whether the server is still on the tailnet after Ubuntu's daily updates"
        ));
    }
    for what in wrong {
        report.note(format!(
            "Ubuntu's daily security updates are not on: {what}"
        ));
    }
    Ok(())
}
