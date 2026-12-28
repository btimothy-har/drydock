//! The part of `system run` that moves Tailscale to another version. Tailscale is the only way into
//! a server, so the new version stays only on a word (`system keep`) that drydock sends over a
//! login made while it runs. Without it, whatever the reason, the old version is put back, from a
//! package that was on the disk before anything was touched.
//!
//! Where the step stands is written before each thing it does, so a step that is cut off anywhere
//! is gone on with: before the install it begins again, in the install it goes back unless the new
//! version is wholly there, after it the check or the wait begins again.
//!
//! dpkg drops the hold of a package it is told to install, so the hold is set again after each
//! install, before the step ends.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::apt::{Apt, last_line, quiet};
use crate::update::{self, Waits, lock, sync};
use crate::{require_root, say, tailnet};
use drydock_core::error::{Error, Result};
use drydock_core::paths::Paths;
use drydock_core::process::{Cmd, Program, Runner};
use drydock_core::system::{Stage, TailscaleStep};
use drydock_core::types::TailscaleVersion;

pub(crate) const PACKAGE: &str = "tailscale";

/// Where the last step stands; `None` before the first.
pub fn load(paths: &Paths) -> Result<Option<TailscaleStep>> {
    update::load(&paths.tailscale_step())
}

fn save(paths: &Paths, step: &TailscaleStep) -> Result<()> {
    update::save(&paths.tailscale_step(), step)
}

// Taken to look at a waiting step and move it on: the word and the end of the wait exclude each
// other.
fn decide(paths: &Paths) -> Result<File> {
    lock(&paths.tailscale_step().with_extension("lock"))
}

/// Writes down that Tailscale is to move to `to`.
pub(crate) fn order(paths: &Paths, to: &TailscaleVersion) -> Result<()> {
    save(
        paths,
        &TailscaleStep {
            to: to.clone(),
            from: None,
            stage: Stage::Preparing,
            why: None,
        },
    )
}

/// Keeps Tailscale at its version for everybody but this step.
pub(crate) fn hold(apt: &Apt) -> Result<()> {
    apt.done("Tailscale could not be held at its version", || {
        Cmd::new(Program::AptMark).args(["hold", PACKAGE])
    })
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

/// Goes on with the step that was ordered and has not ended, if there is one, to its end. Says
/// whether there was one.
pub(crate) fn go_on(paths: &Paths, runner: &Runner, waits: &Waits) -> Result<bool> {
    let Some(step) = load(paths)?.filter(|step| !step.stage.ended()) else {
        return Ok(false);
    };
    Run {
        paths,
        runner,
        apt: Apt {
            runner,
            pause: waits.pause,
        },
        waits,
    }
    .go_on(step)?;
    Ok(true)
}

struct Run<'a> {
    paths: &'a Paths,
    runner: &'a Runner,
    apt: Apt<'a>,
    waits: &'a Waits,
}

/// What dpkg says of the package.
#[derive(PartialEq, Eq)]
struct Installed {
    whole: bool,
    version: String,
}

fn installed(runner: &Runner) -> Result<Installed> {
    let asked = Cmd::new(Program::DpkgQuery).args([
        "--show",
        "--showformat=${db:Status-Status} ${Version}",
        PACKAGE,
    ]);
    let output = runner.run(asked)?;
    let said = String::from_utf8_lossy(&output.stdout);
    let (status, version) = said.trim().split_once(' ').unwrap_or_default();
    Ok(Installed {
        whole: output.status == 0 && status == "installed",
        version: version.to_owned(),
    })
}

/// The installed version; `None` when it is not whole.
pub(crate) fn version(runner: &Runner) -> Result<Option<String>> {
    Ok(Some(installed(runner)?)
        .filter(|now| now.whole)
        .map(|now| now.version))
}

/// What became of the new version.
enum Tried {
    Kept,
    /// Why it cannot stay.
    No(String),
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
                let installed = installed(self.runner).and_then(|now| {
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
        self.apt.configure()?;
        let now = installed(self.runner)?;
        if !now.whole {
            return Err(Error::failure("Tailscale is not installed as a package"));
        }
        if now.version == to.as_str() {
            hold(&self.apt)?;
            return Ok((Stage::Unchanged, now.version));
        }
        let newer = Cmd::new(Program::Dpkg).args([
            "--compare-versions",
            now.version.as_str(),
            "gt",
            to.as_str(),
        ]);
        if self.runner.run(newer)?.status == 0 {
            hold(&self.apt)?;
            return Ok((Stage::Newer, now.version));
        }
        self.clear_packages()?;
        let folder = self.paths.tailscale_packages();
        fs::create_dir_all(&folder)
            .map_err(|e| Error::failure(format!("cannot make {}: {e}", folder.display())))?;
        // Lists that cannot be refreshed may still name both versions: the downloads tell.
        self.apt
            .unlocked(|| quiet("apt-get").args(["-q", "update"]))?;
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
        let output = self.apt.unlocked(|| {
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
            hold(&self.apt)?;
            step.stage = Stage::Checking;
            save(self.paths, step)?;
            self.start_installed(step.to.as_str())?;
            if let Err(seen) = tailnet::wait(self.runner, self.waits, Some(step.to.as_str())) {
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
        hold(&self.apt)?;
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
        while !installed(self.runner).is_ok_and(|now| now.whole && now.version == from) {
            if self.install(&self.old_package()).is_err() {
                let _ = self.apt.configure();
            }
            std::thread::sleep(self.waits.pause);
        }
        while hold(&self.apt).is_err() {
            std::thread::sleep(self.waits.pause);
        }
        let _ = self.start_installed(&from);
        // Whether that brings it back is looked at once the update has ended, without its lock.
        if tailnet::wait(self.runner, self.waits, Some(&from)).is_err() {
            let _ = tailnet::restart(self.runner);
        }
        self.clear_packages()?;
        step.stage = Stage::Restored;
        save(self.paths, &step)
    }

    fn install(&self, package: &Path) -> Result<()> {
        self.apt.done("the install failed", || {
            quiet("dpkg")
                .args(["--force-confold", "--install"])
                .arg(package)
        })
    }

    /// Restarts tailscaled when it runs another version than the installed one. The package's own
    /// scripts restart it, but do not say so when that fails or is forbidden (`policy-rc.d`).
    fn start_installed(&self, version: &str) -> Result<()> {
        match tailnet::tailscaled(self.runner) {
            Ok(status) if status.version != version => tailnet::restart(self.runner),
            _ => Ok(()),
        }
    }
}

fn spoken(time: Duration) -> String {
    match time.as_secs() {
        60 => "1 minute".to_owned(),
        seconds if seconds > 0 && seconds % 60 == 0 => format!("{} minutes", seconds / 60),
        1 => "1 second".to_owned(),
        seconds => format!("{seconds} seconds"),
    }
}
