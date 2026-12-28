//! `system status`: what the server says of itself as a machine. It reads and changes nothing,
//! and any account may ask.

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;

use crate::{say, tailscale, ubuntu};
use drydock_core::error::Result;
use drydock_core::paths::Paths;
use drydock_core::process::Runner;
use drydock_core::request::WireVersion;
use drydock_core::system::{Restart, SystemStatus};

const KERNEL: &str = "vmlinuz-";

/// The numbers of a kernel's release, `6.14.0-29-generic` as 6, 14, 0, 29, which order two
/// releases by age.
fn numbers(release: &str) -> Vec<u64> {
    release
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|part| part.parse().ok())
        .collect()
}

/// The newest installed kernel when the running one is older; `None` too where no kernel is
/// installed, as in a container.
fn newer_kernel(paths: &Paths) -> Option<String> {
    let running = fs::read_to_string(paths.kernel_release()).ok()?;
    let newest = fs::read_dir(paths.boot_dir())
        .ok()?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter_map(|name| Some(name.strip_prefix(KERNEL)?.to_owned()))
        .max_by_key(|release| numbers(release))?;
    (numbers(&newest) > numbers(running.trim())).then(|| format!("linux-image-{newest}"))
}

/// Whether a restart is due: Ubuntu's own mark, which every install leaves that needs one, or a
/// kernel newer than the running one, for a server without the package that leaves the mark.
fn restart(paths: &Paths) -> Restart {
    let mut packages: BTreeSet<String> = fs::read_to_string(paths.restart_packages())
        .unwrap_or_default()
        .lines()
        .map(|line| line.trim().to_owned())
        .filter(|line| !line.is_empty())
        .collect();
    let kernel = newer_kernel(paths);
    let due = paths.restart_required().exists() || kernel.is_some();
    packages.extend(kernel);
    Restart {
        due,
        packages: if due {
            packages.into_iter().collect()
        } else {
            Vec::new()
        },
    }
}

pub fn status(paths: &Paths, runner: &Runner, out: &mut impl Write) -> Result<()> {
    let (ubuntu, tailscale) = (ubuntu::load_step(paths)?, tailscale::load(paths)?);
    // Ended last, so it says whether an update is under way.
    let under_way = tailscale.as_ref().is_some_and(|step| !step.stage.ended());
    let status = SystemStatus {
        version: WireVersion,
        restart: restart(paths),
        unmet: if under_way {
            Vec::new()
        } else {
            ubuntu::unmet(runner)?
        },
        tailscale_version: tailscale::version(runner)?,
        ubuntu,
        tailscale,
    };
    say(out, &serde_json::to_string(&status)?)
}
