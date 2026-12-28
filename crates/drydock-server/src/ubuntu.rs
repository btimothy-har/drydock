//! Ubuntu's packages: the list of what an update would change, which changes nothing on the
//! server, and the update itself, a part of `system run`. It installs what is new, removes no
//! package, and leaves Tailscale to its own step.

use std::fs::{self, DirBuilder, File};
use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::apt::{Apt, last_line, quiet};
use crate::update::{Waits, load, save};
use crate::{say, tailnet, tailscale};
use drydock_core::error::{Error, Result};
use drydock_core::paths::Paths;
use drydock_core::process::{Cmd, Output, Program, Runner};
use drydock_core::request::WireVersion;
use drydock_core::system::{PackageChange, PackageList, UbuntuStage, UbuntuStep};

// Without the first, an update that reached no repository ends well.
const REFRESH: [&str; 4] = ["-q", "-o", "APT::Update::Error-Mode=any", "update"];

// `--with-new-pkgs` lets it bring a new kernel. `--fix-broken` finishes what was cut off, but it
// removes a package whose dependencies cannot be installed, which `upgrade` alone never does: the
// update looks for one first, and runs with `--no-remove`. dpkg's option is in drydock's own apt
// settings too, which a server has only after an apply.
const UPGRADE: [&str; 9] = [
    "-q",
    "-y",
    "--with-new-pkgs",
    "--fix-broken",
    "-o",
    "DPkg::Options::=--force-confold",
    "-o",
    "APT::Keep-Downloaded-Packages=false",
    "upgrade",
];

/// A folder of its own, removed with what is in it when this is dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(path: PathBuf) -> Result<Scratch> {
        DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(|e| Error::failure(format!("cannot make {}: {e}", path.display())))?;
        Ok(Scratch(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// The times go with the lists: apt asks a repository only for what is newer than its list.
fn copy_lists(from: &Path, to: &Path) -> std::io::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        // The folder has a lock file and `partial` too.
        if entry.file_type()?.is_file() && entry.file_name().to_string_lossy().contains('_') {
            let copy = to.join(entry.file_name());
            fs::copy(entry.path(), &copy)?;
            File::options()
                .write(true)
                .open(copy)?
                .set_modified(entry.metadata()?.modified()?)?;
        }
    }
    Ok(())
}

/// `Inst <name> [<version now>] (<new version> <where from> ...`; a package that is new has no
/// version now.
fn change(line: &str) -> Option<PackageChange> {
    let mut words = line.strip_prefix("Inst ")?.split(' ');
    let name = words.next()?.to_owned();
    let mut next = words.next()?;
    let from = next
        .strip_prefix('[')
        .and_then(|now| now.strip_suffix(']'))
        .map(str::to_owned);
    if from.is_some() {
        next = words.next()?;
    }
    Some(PackageChange {
        name,
        from,
        to: next.strip_prefix('(')?.to_owned(),
    })
}

/// The packages a simulated upgrade removes: `Remv <name> [<version>] ...`. One that it installs
/// again, for its old version conflicts with another's new one, counts too: a cut or a failed
/// install while it is out would leave the server without it.
fn removed(simulated: &Output) -> Vec<String> {
    String::from_utf8_lossy(&simulated.stdout)
        .lines()
        .filter_map(|line| line.strip_prefix("Remv ")?.split(' ').next())
        .map(str::to_owned)
        .collect()
}

/// The packages dpkg would remove for those it unpacks, as it says with `--no-act`: `dpkg: yes,
/// will remove <name> in favour of <name>`.
fn replaced(simulated: &Output) -> Vec<String> {
    String::from_utf8_lossy(&simulated.stderr)
        .lines()
        .filter_map(|line| {
            let (_, what) = line.split_once("yes, will remove ")?;
            Some(what.split_once(" in favour of ")?.0.to_owned())
        })
        .collect()
}

/// `system packages`: what an update would change, from package lists refreshed in a copy. It
/// needs no root and leaves the server's own lists as they are.
pub fn list(paths: &Paths, runner: &Runner, out: &mut impl Write) -> Result<()> {
    let scratch =
        Scratch::new((paths.temp_dir()).join(format!("drydock-packages-{}", std::process::id())))?;
    let (lists, cache) = (scratch.0.join("lists"), scratch.0.join("cache"));
    for folder in [lists.join("partial"), cache.join("archives/partial")] {
        fs::create_dir_all(&folder)
            .map_err(|e| Error::failure(format!("cannot make {}: {e}", folder.display())))?;
    }
    // Without the copy apt downloads them all.
    let _ = copy_lists(&paths.package_lists(), &lists);
    let apt = |args: &[&str]| {
        runner.run(
            Cmd::new(Program::AptGet)
                .arg("-o")
                .arg(format!("Dir::State::Lists={}", lists.display()))
                .arg("-o")
                .arg(format!("Dir::Cache={}", cache.display()))
                // Its own account could not write to the folder.
                .args(["-o", "APT::Sandbox::User="])
                .args(args),
        )
    };
    let refreshed = apt(&REFRESH)?;
    let audit = runner.run(Cmd::new(Program::Dpkg).arg("--audit"))?;
    let unfinished = audit.status != 0 || !audit.stdout.trim_ascii().is_empty();
    let mut simulate = vec!["-s"];
    simulate.extend(UPGRADE);
    let simulated = apt(&simulate)?;
    // The update repairs what is unfinished, and what comes after that cannot be known here.
    if simulated.status != 0 && !unfinished {
        return Err(Error::failure(format!(
            "apt cannot say what it would update: {}",
            last_line(&simulated)
        )));
    }
    let blocked_by = removed(&simulated);
    let list = PackageList {
        version: WireVersion,
        packages: String::from_utf8_lossy(&simulated.stdout)
            .lines()
            .filter(|_| blocked_by.is_empty())
            .filter_map(change)
            .filter(|change| change.name != tailscale::PACKAGE)
            .collect(),
        unfinished,
        blocked_by,
        stale: (refreshed.status != 0).then(|| last_line(&refreshed)),
    };
    say(out, &serde_json::to_string(&list)?)
}

/// The installed packages whose dependencies are not met, as `apt-get check` names them:
/// ` <name> : Depends: ...`, with the rest of a package's on lines without a name.
pub(crate) fn unmet(runner: &Runner) -> Result<Vec<String>> {
    let checked = runner.run(
        Cmd::new(Program::AptGet)
            // No lock, for any account may ask, and no cache written.
            .args(["-o", "Debug::NoLocking=1"])
            .args([
                "-o",
                "Dir::Cache::pkgcache=",
                "-o",
                "Dir::Cache::srcpkgcache=",
            ])
            .args(["-q", "check"]),
    )?;
    if checked.status == 0 {
        return Ok(Vec::new());
    }
    let said = [checked.stdout, checked.stderr].concat();
    Ok(String::from_utf8_lossy(&said)
        .lines()
        .filter_map(|line| line.strip_prefix(' ')?.split_once(" : "))
        .map(|(name, _)| name.trim().to_owned())
        .collect())
}

pub fn load_step(paths: &Paths) -> Result<Option<UbuntuStep>> {
    load(&paths.ubuntu_step())
}

/// Writes down that the packages are to be brought up to date.
pub(crate) fn order(paths: &Paths) -> Result<()> {
    save(
        &paths.ubuntu_step(),
        &UbuntuStep {
            stage: UbuntuStage::Preparing,
            why: None,
        },
    )
}

/// The update that was ordered and has not ended, if there is one, from wherever it was cut.
/// Says whether there was one.
pub(crate) fn go_on(paths: &Paths, runner: &Runner, waits: &Waits) -> Result<bool> {
    let Some(mut step) = load_step(paths)?.filter(|step| !step.stage.ended()) else {
        return Ok(false);
    };
    let ubuntu = Ubuntu {
        paths,
        apt: Apt {
            runner,
            pause: waits.pause,
        },
        waits,
    };
    let cut_off = step.stage == UbuntuStage::Updating;
    let before = ubuntu.installed()?;
    step.stage = UbuntuStage::Updating;
    save(&paths.ubuntu_step(), &step)?;
    match ubuntu.update() {
        Ok(()) if cut_off || ubuntu.installed()? != before => step.stage = UbuntuStage::Updated,
        Ok(()) => step.stage = UbuntuStage::Unchanged,
        Err(e) => {
            step.stage = UbuntuStage::Failed;
            step.why = Some(e.message);
        }
    }
    // Before the end is written down, so that the check is made after a cut too. What it cannot
    // put right is looked at again once the update has ended.
    let _ = tailnet::mend(runner, waits, || Ok(None));
    save(&paths.ubuntu_step(), &step)?;
    Ok(true)
}

struct Ubuntu<'a> {
    paths: &'a Paths,
    apt: Apt<'a>,
    waits: &'a Waits,
}

impl Ubuntu<'_> {
    /// Every package with its state and version.
    fn installed(&self) -> Result<Vec<u8>> {
        let asked = Cmd::new(Program::DpkgQuery).args([
            "--show",
            "--showformat=${binary:Package} ${db:Status-Status} ${Version}\n",
        ]);
        Ok(self.apt.runner.run(asked)?.stdout)
    }

    fn update(&self) -> Result<()> {
        // Lists that cannot be refreshed may still name updates, which are better than none.
        let refreshed = self.refresh();
        self.unpack_again()?;
        // The upgrade finishes some packages that dpkg alone cannot.
        let _ = self.apt.configure();
        // Without the hold, the upgrade would move it with nothing to put the old one back.
        tailscale::hold(&self.apt)?;
        let simulated = self
            .apt
            .unlocked(|| quiet("apt-get").arg("-s").args(UPGRADE))?;
        let removed = removed(&simulated);
        if !removed.is_empty() {
            return Err(Error::failure(format!(
                "no package was updated, for apt would have to remove {}, for good or for a moment",
                removed.join(", ")
            )));
        }
        self.apt.done("apt could not update the packages", || {
            quiet("apt-get").arg("--no-remove").args(UPGRADE)
        })?;
        refreshed
    }

    /// Right after a boot there may be no network yet.
    fn refresh(&self) -> Result<()> {
        let end = Instant::now() + self.waits.check;
        loop {
            let refreshed = self
                .apt
                .done("the package lists could not be refreshed", || {
                    quiet("apt-get").args(REFRESH)
                });
            if refreshed.is_ok() || Instant::now() >= end {
                return refreshed;
            }
            std::thread::sleep(self.waits.pause);
        }
    }

    /// A package that was cut off while dpkg unpacked it stops every later upgrade, and neither
    /// `dpkg --configure` nor `apt-get --fix-broken` repairs it. Its new version, unpacked over
    /// it, does.
    fn unpack_again(&self) -> Result<()> {
        let asked = Cmd::new(Program::DpkgQuery).args([
            "--show",
            "--showformat=${db:Status-Status} ${db:Status-Eflag} ${binary:Package}\n",
        ]);
        let listed = self.apt.runner.run(asked)?.stdout;
        let listed = String::from_utf8_lossy(&listed);
        let half: Vec<&str> = listed
            .lines()
            .filter(|line| line.starts_with("half-installed ") || line.contains(" reinstreq "))
            .filter_map(|line| line.rsplit(' ').next())
            .filter(|name| *name != tailscale::PACKAGE)
            .collect();
        if half.is_empty() {
            return Ok(());
        }
        let folder = self.paths.half_unpacked();
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder)
            .map_err(|e| Error::failure(format!("cannot make {}: {e}", folder.display())))?;
        let folder = Scratch(folder);
        self.apt.done(
            &format!("{} could not be downloaded again", half.join(", ")),
            || {
                quiet("apt-get")
                    .args(["-q", "download"])
                    .args(&half)
                    .current_dir(&folder.0)
            },
        )?;
        let unpack = |more: &[&str]| {
            quiet("dpkg")
                .args(more)
                .args(["--force-confold", "--recursive", "--unpack"])
                .arg(&folder.0)
        };
        // dpkg removes what a new version replaces, and has no option against it.
        let mut replaced = replaced(&self.apt.unlocked(|| unpack(&["--no-act"]))?);
        replaced.retain(|name| !half.contains(&name.as_str()));
        if !replaced.is_empty() {
            return Err(Error::failure(format!(
                "no package was updated, for the repair of {}, which was cut off in its unpack, would remove {}",
                half.join(", "),
                replaced.join(", ")
            )));
        }
        self.apt.done(
            &format!("{} could not be unpacked again", half.join(", ")),
            || unpack(&[]),
        )
    }
}
