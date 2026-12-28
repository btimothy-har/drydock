//! The update of the system: Ubuntu's packages, then Tailscale. It hangs on nobody's connection:
//! `system start` writes down what is wanted and starts a unit, and `system run`, which the unit
//! runs now and at every boot, does the work or goes on with it.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::Duration;

use crate::platform::{point, tool_path};
use crate::{require_root, say, systemctl, tailnet, tailscale, ubuntu};
use drydock_core::error::{Error, Result};
use drydock_core::files;
use drydock_core::paths::{Paths, SYSTEM_TOOL_LINK};
use drydock_core::process::Runner;
use drydock_core::types::TailscaleVersion;
use serde::Serialize;
use serde::de::DeserializeOwned;

const UNIT: &str = "drydock-system.service";
const CHECK_WAIT_VAR: &str = "DRYDOCK_TAILSCALE_CHECK_WAIT";
const WORD_WAIT_VAR: &str = "DRYDOCK_TAILSCALE_WORD_WAIT";

/// How long the update waits for what it cannot hurry.
pub struct Waits {
    /// For the server to be back on the tailnet, and for the network after a boot.
    pub check: Duration,
    /// For drydock's word, once it is.
    pub word: Duration,
    /// Between two looks at either, and before a taken lock is tried again.
    pub pause: Duration,
}

impl Waits {
    /// 3 minutes and 10 minutes, or the whole seconds in `DRYDOCK_TAILSCALE_CHECK_WAIT` and
    /// `DRYDOCK_TAILSCALE_WORD_WAIT`.
    pub fn from_env() -> Result<Waits> {
        let seconds = |name: &str, default: u64| match std::env::var(name) {
            Ok(value) if !value.is_empty() => value
                .parse()
                .map_err(|_| Error::failure(format!("{name} must be a whole number of seconds"))),
            _ => Ok(default),
        };
        Ok(Waits {
            check: Duration::from_secs(seconds(CHECK_WAIT_VAR, 180)?),
            word: Duration::from_secs(seconds(WORD_WAIT_VAR, 600)?),
            pause: Duration::from_secs(1),
        })
    }
}

// Nothing here waits for the network or for tailscaled: a tailscaled that does not start must not
// hold up what puts the old one back. A child of the program gets its LANG, so apt and dpkg say
// what `Apt` looks for.
fn unit() -> String {
    format!(
        "[Unit]\nDescription=drydock's update of the system\nStartLimitIntervalSec=0\n\n[Service]\nEnvironment=LANG=C.UTF-8\nExecStart={SYSTEM_TOOL_LINK}/bin/drydock-server system run\nRestart=on-failure\nRestartSec=10\nTimeoutStartSec=infinity\nOOMScoreAdjust=-900\n\n[Install]\nWantedBy=multi-user.target\n"
    )
}

/// Where a part of the update stands, as `save` wrote it; `None` before the first.
pub(crate) fn load<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    files::read_optional(path)?
        .map(|text| {
            serde_json::from_str(&text)
                .map_err(|e| Error::failure(format!("{}: {e}", path.display())))
        })
        .transpose()
}

/// Writes down where a part stands. It is on the disk when this returns, its name included.
pub(crate) fn save<T: Serialize>(path: &Path, step: &T) -> Result<()> {
    let text = format!("{}\n", serde_json::to_string(step)?);
    files::write_atomic(path, text.as_bytes(), 0o644, 0o755)?;
    sync(path.parent().unwrap_or(Path::new("/")))
}

pub(crate) fn sync(path: &Path) -> Result<()> {
    File::open(path)
        .and_then(|file| file.sync_all())
        .map_err(|e| Error::failure(format!("cannot write {}: {e}", path.display())))
}

/// Holds a lock file, private to root, until the `File` is dropped; what the program starts does
/// not inherit it.
pub(crate) fn lock(path: &Path) -> Result<File> {
    let fail = |e: std::io::Error| Error::failure(format!("cannot lock {}: {e}", path.display()));
    let parent = path.parent().unwrap_or(Path::new("/"));
    fs::create_dir_all(parent).map_err(fail)?;
    let file = OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(path)
        .map_err(fail)?;
    file.lock().map_err(fail)?;
    Ok(file)
}

/// Writes down that Ubuntu's packages are to be brought up to date and Tailscale is to move to
/// `to`, and starts the unit, which goes on by itself. It runs under the server's lock, which the
/// unit waits for. An update that has not ended is started again as it is, not replaced; the
/// Tailscale step is written last and ends last, so it says whether one has.
pub fn start(
    exe: &Path,
    paths: &Paths,
    runner: &Runner,
    to: &TailscaleVersion,
    out: &mut impl Write,
) -> Result<()> {
    require_root(runner, "system start")?;
    let under_way = tailscale::load(paths)?.filter(|step| !step.stage.ended());
    if under_way.is_none() {
        point(&paths.system_tool_link(), tool_path(paths, exe)?)
            .map_err(|e| Error::failure(format!("cannot link the tool: {e}")))?;
        files::write_atomic(&paths.system_unit(), unit().as_bytes(), 0o644, 0o755)?;
        // Before anything is written down: from then on a boot has to find the unit.
        for args in [&["daemon-reload"][..], &["enable", UNIT]] {
            systemctl(runner, args)?;
        }
        ubuntu::order(paths)?;
        tailscale::order(paths, to)?;
    }
    systemctl(runner, &["start", "--no-block", UNIT])?;
    match under_way {
        Some(step) => say(out, &format!("tailscale {}: already under way", step.to)),
        None => say(out, &format!("tailscale {to}: started")),
    }
}

/// Goes on with the update that has not ended, if there is one, to its end.
pub fn run(paths: &Paths, runner: &Runner, waits: &Waits) -> Result<()> {
    require_root(runner, "system run")?;
    let alone = lock(&paths.lock_file())?;
    let packages = ubuntu::go_on(paths, runner, waits)?;
    let tailscale = tailscale::go_on(paths, runner, waits)?;
    drop(alone);
    if packages || tailscale {
        tailnet::look_later(runner);
    }
    Ok(())
}
