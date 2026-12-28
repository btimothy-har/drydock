//! The step that moves Tailscale to another version. Tailscale is the only way into a server, so
//! the step hangs on nobody's connection: `system start` writes down what is wanted and starts a
//! unit, and `system run`, which the unit runs now and at every boot, does the work. The new
//! version stays only on a word (`system keep`) that drydock sends over a login made while it
//! runs. Without it, whatever the reason, the old version is put back, from a package that was on
//! the disk before anything was touched.
//!
//! Where the step stands is written before each thing it does, so a step that is cut off anywhere
//! is gone on with: before the install it begins again, in the install it goes back unless the new
//! version is wholly there, after it the check or the wait begins again.
//!
//! dpkg drops the hold of a package it is told to install, so the hold is set again after each
//! install, before the step ends.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::platform::{point, tool_path};
use crate::{require_root, say};
use drydock_core::error::{Error, Result};
use drydock_core::files;
use drydock_core::paths::{Paths, SYSTEM_TOOL_LINK};
use drydock_core::process::{Cmd, Output, Program, Runner};
use drydock_core::system::{Stage, TailscaleStep};
use drydock_core::types::TailscaleVersion;

const PACKAGE: &str = "tailscale";
const UNIT: &str = "drydock-system.service";
const CHECK_WAIT_VAR: &str = "DRYDOCK_TAILSCALE_CHECK_WAIT";
const WORD_WAIT_VAR: &str = "DRYDOCK_TAILSCALE_WORD_WAIT";

/// How long the step waits for what it cannot hurry.
pub struct Waits {
    /// For the server to be back on the tailnet.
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
// what `lock_taken` looks for.
fn unit() -> String {
    format!(
        "[Unit]\nDescription=drydock's update of the system\nStartLimitIntervalSec=0\n\n[Service]\nEnvironment=LANG=C.UTF-8\nExecStart={SYSTEM_TOOL_LINK}/bin/drydock-server system run\nRestart=on-failure\nRestartSec=10\nTimeoutStartSec=infinity\nOOMScoreAdjust=-900\n\n[Install]\nWantedBy=multi-user.target\n"
    )
}

/// Where the last step stands; `None` before the first.
pub fn load(paths: &Paths) -> Result<Option<TailscaleStep>> {
    let path = paths.tailscale_step();
    files::read_optional(&path)?
        .map(|text| {
            serde_json::from_str(&text)
                .map_err(|e| Error::failure(format!("{}: {e}", path.display())))
        })
        .transpose()
}

// The step is on the disk when this returns, its name included.
fn save(paths: &Paths, step: &TailscaleStep) -> Result<()> {
    let path = paths.tailscale_step();
    let text = format!("{}\n", serde_json::to_string(step)?);
    files::write_atomic(&path, text.as_bytes(), 0o644, 0o755)?;
    sync(path.parent().unwrap_or(Path::new("/")))
}

fn sync(path: &Path) -> Result<()> {
    File::open(path)
        .and_then(|file| file.sync_all())
        .map_err(|e| Error::failure(format!("cannot write {}: {e}", path.display())))
}

/// Holds a lock file, private to root, until the `File` is dropped; what the program starts does
/// not inherit it.
fn lock(path: &Path) -> Result<File> {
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

// Taken to look at a waiting step and move it on: the word and the end of the wait exclude each
// other.
fn decide(paths: &Paths) -> Result<File> {
    lock(&paths.tailscale_step().with_extension("lock"))
}

/// Writes down that Tailscale is to move to `to` and starts the unit, which goes on by itself. It
/// runs under the server's lock, which the unit waits for. A step that has not ended is started
/// again as it is, not replaced.
pub fn start(
    exe: &Path,
    paths: &Paths,
    runner: &Runner,
    to: &TailscaleVersion,
    out: &mut impl Write,
) -> Result<()> {
    require_root(runner, "system start")?;
    let under_way = load(paths)?.filter(|step| !step.stage.ended());
    if under_way.is_none() {
        point(&paths.system_tool_link(), tool_path(paths, exe)?)
            .map_err(|e| Error::failure(format!("cannot link the tool: {e}")))?;
        files::write_atomic(&paths.system_unit(), unit().as_bytes(), 0o644, 0o755)?;
        // Before the step is written down: from then on a boot has to find the unit.
        for args in [&["daemon-reload"][..], &["enable", UNIT]] {
            systemctl(runner, args)?;
        }
        save(
            paths,
            &TailscaleStep {
                to: to.clone(),
                from: None,
                stage: Stage::Preparing,
                why: None,
            },
        )?;
    }
    systemctl(runner, &["start", "--no-block", UNIT])?;
    match under_way {
        Some(step) => say(out, &format!("tailscale {}: already under way", step.to)),
        None => say(out, &format!("tailscale {to}: started")),
    }
}

fn systemctl(runner: &Runner, args: &[&str]) -> Result<()> {
    match runner.run(Cmd::new(Program::Systemctl).args(args))?.status {
        0 => Ok(()),
        status => Err(Error::failure(format!(
            "systemctl {} failed (exit {status})",
            args.join(" ")
        ))),
    }
}

/// drydock's word that it logged in while `running` runs. It counts only while the step waits for
/// it, and only for the version the step installed.
pub fn keep(
    paths: &Paths,
    runner: &Runner,
    running: &TailscaleVersion,
    out: &mut impl Write,
) -> Result<()> {
    require_root(runner, "system keep")?;
    let _deciding = decide(paths)?;
    let refused = |why: &str| {
        Err(Error::failure(format!(
            "tailscale {running} is not kept: {why}"
        )))
    };
    let Some(mut step) = load(paths)? else {
        return refused("no update of it was started");
    };
    if step.to != *running {
        return refused(&format!("the server updates it to {}", step.to));
    }
    match step.stage {
        Stage::Waiting => {
            step.stage = Stage::Kept;
            save(paths, &step)?;
        }
        Stage::Kept | Stage::Updated => {}
        Stage::Preparing | Stage::Installing | Stage::Checking => {
            return refused("the server does not wait for the word yet");
        }
        Stage::Restoring | Stage::Restored => {
            return refused("the version before it is put back");
        }
        Stage::Unchanged | Stage::Newer | Stage::Failed => {
            return refused("the update changed nothing");
        }
    }
    say(out, &format!("tailscale {running} is kept"))
}

/// Goes on with the step that has not ended, if there is one, to its end.
pub fn run(paths: &Paths, runner: &Runner, waits: &Waits) -> Result<()> {
    require_root(runner, "system run")?;
    let _alone = lock(&paths.lock_file())?;
    let Some(step) = load(paths)? else {
        return Ok(());
    };
    Run {
        paths,
        runner,
        waits,
    }
    .go_on(step)
}

struct Run<'a> {
    paths: &'a Paths,
    runner: &'a Runner,
    waits: &'a Waits,
}

/// What dpkg says of the package.
#[derive(PartialEq, Eq)]
struct Installed {
    whole: bool,
    version: String,
}

/// What the running tailscaled says of itself.
struct Tailscaled {
    version: String,
    state: String,
    /// ASSUMPTION: the control server has this machine as connected. A wrong yes costs the wait
    /// for drydock's word, and nothing else.
    online: bool,
}

/// What became of the new version.
enum Tried {
    Kept,
    /// Why it cannot stay.
    No(String),
}

// What apt and dpkg say when another program holds a lock of theirs: their exit status is the one
// of any other failure.
fn lock_taken(output: &Output) -> bool {
    let said = String::from_utf8_lossy(&output.stderr);
    output.status != 0
        && [
            "Could not get lock",
            "Unable to lock",
            "Unable to acquire the dpkg",
            "frontend lock",
            "database lock",
        ]
        .iter()
        .any(|words| said.contains(words))
}

fn last_line(output: &Output) -> String {
    let said = String::from_utf8_lossy(&output.stderr);
    let last = said.lines().map(str::trim).rfind(|line| !line.is_empty());
    last.unwrap_or("it said nothing").to_owned()
}

impl Run<'_> {
    fn go_on(&self, mut step: TailscaleStep) -> Result<()> {
        if step.stage == Stage::Preparing {
            match self.prepare(&step.to) {
                Ok((stage, from)) => {
                    step.stage = stage;
                    step.from = Some(from);
                }
                Err(e) => {
                    step.stage = Stage::Failed;
                    step.why = Some(e.message);
                }
            }
            save(self.paths, &step)?;
            if step.stage == Stage::Installing {
                let installed = self.install(&self.new_package());
                return self.settle(step, installed);
            }
            return self.clear_packages();
        }
        match step.stage {
            Stage::Installing => {
                let installed = self.installed().and_then(|now| {
                    if now.whole && now.version == step.to.as_str() {
                        Ok(())
                    } else {
                        Err(Error::failure("the server stopped during the install"))
                    }
                });
                self.settle(step, installed)
            }
            Stage::Checking | Stage::Waiting => self.settle(step, Ok(())),
            Stage::Kept => self.finish(step),
            Stage::Restoring => self.restore(step),
            _ => Ok(()),
        }
    }

    /// From the install on: whatever goes wrong here ends with the old version back.
    fn settle(&self, mut step: TailscaleStep, installed: Result<()>) -> Result<()> {
        let tried = installed.and_then(|()| self.try_new(&mut step));
        match tried {
            Ok(Tried::Kept) => {
                step.stage = Stage::Kept;
                self.finish(step)
            }
            Ok(Tried::No(why)) | Err(Error { message: why, .. }) => {
                step.stage = Stage::Restoring;
                step.why = Some(why);
                self.restore(step)
            }
        }
    }

    /// Everything that can be done before the installed version is touched: what is next, and the
    /// version there is now.
    fn prepare(&self, to: &TailscaleVersion) -> Result<(Stage, String)> {
        let repair =
            self.unlocked(|| quiet("dpkg").args(["--force-confold", "--configure", "-a"]))?;
        if repair.status != 0 {
            return Err(Error::failure(format!(
                "dpkg was cut off before and could not be repaired: {}",
                last_line(&repair)
            )));
        }
        let now = self.installed()?;
        if !now.whole {
            return Err(Error::failure("Tailscale is not installed as a package"));
        }
        if now.version == to.as_str() {
            self.hold()?;
            return Ok((Stage::Unchanged, now.version));
        }
        let newer = Cmd::new(Program::Dpkg).args([
            "--compare-versions",
            now.version.as_str(),
            "gt",
            to.as_str(),
        ]);
        if self.runner.run(newer)?.status == 0 {
            self.hold()?;
            return Ok((Stage::Newer, now.version));
        }
        self.clear_packages()?;
        let folder = self.paths.tailscale_packages();
        fs::create_dir_all(&folder)
            .map_err(|e| Error::failure(format!("cannot make {}: {e}", folder.display())))?;
        // Lists that cannot be refreshed may still name both versions: the downloads tell.
        self.unlocked(|| quiet("apt-get").args(["-q", "update"]))?;
        self.fetch(&now.version, &self.old_package())?;
        self.fetch(to.as_str(), &self.new_package())?;
        sync(&folder)?;
        Ok((Stage::Installing, now.version))
    }

    fn old_package(&self) -> PathBuf {
        self.paths.tailscale_packages().join("old.deb")
    }

    fn new_package(&self) -> PathBuf {
        self.paths.tailscale_packages().join("new.deb")
    }

    /// Downloads one version, which apt checks against the repository's signature.
    fn fetch(&self, version: &str, to: &Path) -> Result<()> {
        let folder = self.paths.tailscale_packages();
        let missing = |why: String| {
            Error::failure(format!(
                "Tailscale {version} could not be downloaded: {why}"
            ))
        };
        let output = self.unlocked(|| {
            quiet("apt-get")
                .args(["-q", "download"])
                .arg(format!("{PACKAGE}={version}"))
                .current_dir(&folder)
        })?;
        if output.status != 0 {
            return Err(missing(last_line(&output)));
        }
        let start = format!("{PACKAGE}_{version}_");
        let found = fs::read_dir(&folder)
            .map_err(|e| missing(e.to_string()))?
            .filter_map(|entry| Some(entry.ok()?.path()))
            .find(|path| {
                (path.file_name()).is_some_and(|name| name.to_string_lossy().starts_with(&start))
            })
            .ok_or_else(|| missing("apt left no package".to_owned()))?;
        fs::rename(found, to).map_err(|e| missing(e.to_string()))?;
        sync(to)
    }

    fn clear_packages(&self) -> Result<()> {
        let folder = self.paths.tailscale_packages();
        match fs::remove_dir_all(&folder) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Error::failure(format!(
                "cannot remove {}: {e}",
                folder.display()
            ))),
            _ => Ok(()),
        }
    }

    /// The check and the wait, from where the step stands.
    fn try_new(&self, step: &mut TailscaleStep) -> Result<Tried> {
        if step.stage != Stage::Waiting {
            self.hold()?;
            step.stage = Stage::Checking;
            save(self.paths, step)?;
            self.start_installed(step.to.as_str())?;
            if let Err(seen) = self.back_on_the_tailnet(step.to.as_str()) {
                return Ok(Tried::No(format!(
                    "the server was not back on the tailnet with {} within {}: {seen}",
                    step.to,
                    spoken(self.waits.check)
                )));
            }
            step.stage = Stage::Waiting;
            save(self.paths, step)?;
        }
        let end = Instant::now() + self.waits.word;
        while Instant::now() < end {
            if self.kept()? {
                return Ok(Tried::Kept);
            }
            std::thread::sleep(self.waits.pause);
        }
        let _deciding = decide(self.paths)?;
        if self.kept()? {
            return Ok(Tried::Kept);
        }
        let why = format!(
            "drydock did not log in again within {}",
            spoken(self.waits.word)
        );
        // Written while no word can come; the one that comes later finds it.
        step.stage = Stage::Restoring;
        step.why = Some(why.clone());
        save(self.paths, step)?;
        Ok(Tried::No(why))
    }

    fn kept(&self) -> Result<bool> {
        Ok(load(self.paths)?.is_some_and(|step| step.stage == Stage::Kept))
    }

    fn finish(&self, mut step: TailscaleStep) -> Result<()> {
        self.hold()?;
        self.clear_packages()?;
        step.stage = Stage::Updated;
        save(self.paths, &step)
    }

    /// Puts the old version back and does not give up: as long as it is not back, nobody can enter
    /// the server to do it by hand.
    fn restore(&self, mut step: TailscaleStep) -> Result<()> {
        // On a full disk this fails, and the old version matters more.
        let _ = fs::remove_file(self.new_package());
        let _ = save(self.paths, &step);
        let from = step.from.clone().unwrap_or_default();
        while !self
            .installed()
            .is_ok_and(|now| now.whole && now.version == from)
        {
            if self.install(&self.old_package()).is_err() {
                let _ =
                    self.unlocked(|| quiet("dpkg").args(["--force-confold", "--configure", "-a"]));
            }
            std::thread::sleep(self.waits.pause);
        }
        while self.hold().is_err() {
            std::thread::sleep(self.waits.pause);
        }
        let _ = self.start_installed(&from);
        // A tailscaled that lost its connection may not dial again by itself.
        while self.back_on_the_tailnet(&from).is_err() {
            let _ = systemctl(self.runner, &["restart", "tailscaled"]);
        }
        self.clear_packages()?;
        step.stage = Stage::Restored;
        save(self.paths, &step)
    }

    /// Runs the command again for as long as another program holds the lock it needs. What `make`
    /// gives has to be safe to run again.
    fn unlocked(&self, make: impl Fn() -> Cmd) -> Result<Output> {
        loop {
            let output = self.runner.run(make())?;
            if !lock_taken(&output) {
                return Ok(output);
            }
            std::thread::sleep(self.waits.pause);
        }
    }

    fn install(&self, package: &Path) -> Result<()> {
        let output = self.unlocked(|| {
            quiet("dpkg")
                .args(["--force-confold", "--install"])
                .arg(package)
        })?;
        if output.status == 0 {
            return Ok(());
        }
        Err(Error::failure(format!(
            "the install failed: {}",
            last_line(&output)
        )))
    }

    fn hold(&self) -> Result<()> {
        let output = self.unlocked(|| Cmd::new(Program::AptMark).args(["hold", PACKAGE]))?;
        if output.status == 0 {
            return Ok(());
        }
        Err(Error::failure(format!(
            "Tailscale could not be held at its version: {}",
            last_line(&output)
        )))
    }

    fn installed(&self) -> Result<Installed> {
        let asked = Cmd::new(Program::DpkgQuery).args([
            "--show",
            "--showformat=${db:Status-Status} ${Version}",
            PACKAGE,
        ]);
        let output = self.runner.run(asked)?;
        let said = String::from_utf8_lossy(&output.stdout);
        let (status, version) = said.trim().split_once(' ').unwrap_or_default();
        Ok(Installed {
            whole: output.status == 0 && status == "installed",
            version: version.to_owned(),
        })
    }

    /// Restarts tailscaled when it runs another version than the installed one. The package's own
    /// scripts restart it, but do not say so when that fails or is forbidden (`policy-rc.d`).
    fn start_installed(&self, version: &str) -> Result<()> {
        match self.tailscaled() {
            Ok(status) if status.version != version => {
                systemctl(self.runner, &["restart", "tailscaled"])
            }
            _ => Ok(()),
        }
    }

    /// Waits until the running tailscaled is `version` and says that it is on the tailnet; else
    /// what it said last.
    fn back_on_the_tailnet(&self, version: &str) -> Result<(), String> {
        let end = Instant::now() + self.waits.check;
        loop {
            let Err(seen) = self.look(version) else {
                return Ok(());
            };
            if Instant::now() >= end {
                return Err(seen);
            }
            std::thread::sleep(self.waits.pause);
        }
    }

    fn look(&self, version: &str) -> Result<(), String> {
        let status = self.tailscaled()?;
        if status.version != version {
            Err(format!("tailscaled runs {}", status.version))
        } else if status.state != "Running" {
            Err(format!("tailscaled says {}", status.state))
        } else if !status.online {
            Err("tailscaled says it is offline".to_owned())
        } else {
            Ok(())
        }
    }

    fn tailscaled(&self) -> Result<Tailscaled, String> {
        let asked = Cmd::new(Program::Tailscale)
            .args(["status", "--json"])
            .within(Duration::from_secs(15));
        let output = self.runner.run(asked).map_err(|e| e.message)?;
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
}

// apt or dpkg told that nobody is there to answer a question.
fn quiet(program: &str) -> Cmd {
    Cmd::new(Program::Env)
        .arg("DEBIAN_FRONTEND=noninteractive")
        .arg(program)
}

fn spoken(time: Duration) -> String {
    match time.as_secs() {
        60 => "1 minute".to_owned(),
        seconds if seconds > 0 && seconds % 60 == 0 => format!("{} minutes", seconds / 60),
        1 => "1 second".to_owned(),
        seconds => format!("{seconds} seconds"),
    }
}
