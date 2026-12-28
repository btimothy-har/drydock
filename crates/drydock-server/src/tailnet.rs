//! Whether the server is on the tailnet, which is the only way into it, and a restart of
//! tailscaled when it is not. An upgrade of the `nftables` package restarts the firewall, and a
//! tailscaled that lost its connection that way does not dial again by itself.

use std::fs::File;
use std::time::{Duration, Instant};

use crate::update::{Waits, lock};
use crate::{require_root, systemctl};
use drydock_core::error::{Error, Result};
use drydock_core::paths::{Paths, SYSTEM_TOOL_LINK, TOOL_LINK};
use drydock_core::process::{Cmd, Program, Runner};

/// The unit that looks after each of Ubuntu's daily upgrades.
pub const DAILY_UNIT: &str = "drydock-tailnet.service";
/// The one that looks after an update of drydock's.
const LATE_UNIT: &str = "drydock-tailnet-late";

// A look that ends badly is repeated, after 1 minute at first and an hour in the end: when the
// server only seems to be off the tailnet, each restart of tailscaled cuts who is logged in.
const AGAIN: [&str; 5] = [
    "Type=oneshot",
    "Restart=on-failure",
    "RestartSec=60",
    "RestartSteps=6",
    "RestartMaxDelaySec=3600",
];

/// Wanted by Ubuntu's daily upgrade and ordered after it, so it starts once that has ended, well
/// or not.
pub fn daily_unit() -> String {
    format!(
        "[Unit]\nDescription=drydock's look at the tailnet after Ubuntu's daily upgrade\nAfter=apt-daily-upgrade.service\nStartLimitIntervalSec=0\n\n[Service]\n{}\nExecStart={TOOL_LINK}/bin/drydock-server system check\n\n[Install]\nWantedBy=apt-daily-upgrade.service\n",
        AGAIN.join("\n")
    )
}

/// Starts the look in a unit of its own, which goes on without its caller. One that is there
/// already does the same.
pub(crate) fn look_later(runner: &Runner) {
    let start = Cmd::new(Program::SystemdRun)
        .args(["--no-block", "--collect", "--quiet"])
        .arg(format!("--unit={LATE_UNIT}"))
        .args(AGAIN.map(|property| format!("--property={property}")))
        .arg(format!("{SYSTEM_TOOL_LINK}/bin/drydock-server"))
        .args(["system", "check"]);
    let _ = runner.run(start);
}

/// What the running tailscaled says of itself.
pub(crate) struct Tailscaled {
    pub version: String,
    state: String,
    /// ASSUMPTION: the control server has this machine as connected. After a wrong yes an update
    /// still waits for drydock's word; after a wrong no tailscaled is restarted, at growing gaps.
    online: bool,
}

pub(crate) fn tailscaled(runner: &Runner) -> Result<Tailscaled, String> {
    let asked = Cmd::new(Program::Tailscale)
        .args(["status", "--json"])
        .within(Duration::from_secs(15));
    let output = runner.run(asked).map_err(|e| e.message)?;
    let status: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|_| "tailscaled does not answer".to_owned())?;
    // `1.106.4-t0123abcd-g4567ef`: the version, then the commits it was built from.
    let version = status["Version"].as_str().unwrap_or_default();
    Ok(Tailscaled {
        version: version.split('-').next().unwrap_or_default().to_owned(),
        state: (status["BackendState"].as_str().unwrap_or_default()).to_owned(),
        online: status["Self"]["Online"] == true,
    })
}

fn look(runner: &Runner, version: Option<&str>) -> Result<(), String> {
    let status = tailscaled(runner)?;
    if version.is_some_and(|version| version != status.version) {
        Err(format!("tailscaled runs {}", status.version))
    } else if status.state != "Running" {
        Err(format!("tailscaled says {}", status.state))
    } else if !status.online {
        Err("tailscaled says it is offline".to_owned())
    } else {
        Ok(())
    }
}

/// Waits until tailscaled, the one of `version` where one is given, says that it is on the
/// tailnet; else what it said last.
pub(crate) fn wait(runner: &Runner, waits: &Waits, version: Option<&str>) -> Result<(), String> {
    let end = Instant::now() + waits.check;
    loop {
        let Err(seen) = look(runner, version) else {
            return Ok(());
        };
        if Instant::now() >= end {
            return Err(seen);
        }
        std::thread::sleep(waits.pause);
    }
}

pub(crate) fn restart(runner: &Runner) -> Result<()> {
    systemctl(runner, &["restart", "tailscaled"])
}

/// Whether the firewall was started after tailscaled, whose connection it then knows nothing of.
/// Times that cannot be read are no yes: what tailscaled says of itself still decides then.
fn cut_by_the_firewall(runner: &Runner) -> bool {
    let started = |unit: &str| -> Option<u64> {
        let asked = Cmd::new(Program::Systemctl).args([
            "show",
            "--property=ActiveEnterTimestampMonotonic",
            "--value",
            unit,
        ]);
        let output = runner.run(asked).ok()?;
        String::from_utf8(output.stdout).ok()?.trim().parse().ok()
    };
    started("tailscaled.service")
        .zip(started("nftables.service"))
        .is_some_and(|(tailscaled, firewall)| tailscaled > 0 && firewall > tailscaled)
}

/// Restarts tailscaled when the server is off the tailnet, or lost its connection to a new
/// firewall, which tailscaled itself notices late. `alone` gives what keeps other changes of the
/// server away during the restart.
pub(crate) fn mend(
    runner: &Runner,
    waits: &Waits,
    alone: impl FnOnce() -> Result<Option<File>>,
) -> Result<()> {
    if !cut_by_the_firewall(runner) && wait(runner, waits, None).is_ok() {
        return Ok(());
    }
    let held = alone()?;
    // Whoever had the lock may have restarted it.
    if cut_by_the_firewall(runner) || look(runner, None).is_err() {
        restart(runner)?;
    }
    drop(held);
    wait(runner, waits, None)
        .map_err(|seen| Error::failure(format!("the server is not on the tailnet: {seen}")))
}

/// `system check`: `mend`, once tailscaled has had the time to notice a lost connection (up to 2
/// minutes). The server's lock is held for a restart alone.
pub fn check(paths: &Paths, runner: &Runner, waits: &Waits) -> Result<()> {
    require_root(runner, "system check")?;
    std::thread::sleep(waits.check);
    mend(runner, waits, || lock(&paths.lock_file()).map(Some))
}
