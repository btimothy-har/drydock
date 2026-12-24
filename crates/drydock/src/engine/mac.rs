//! `drydock toolchain --local`: the toolchain of the person's own account on this Mac. Its lists
//! are kept in a file on the Mac, never in 1Password; the tree is written to
//! drydock's folder and switched there by the same
//! `toolchain.sh` a server runs, and the marker beside it says what the last switch that ended
//! well left, with the tree's lock. With the profile `private`, the Mac's own address is the
//! file's when it has one, else read from Tailscale at each plan and never kept in 1Password;
//! with the profile `identity`, git's name and email are set in the plain `~/.gitconfig` before
//! the switch.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, TryLockError};
use std::io::ErrorKind;
use std::net::Ipv4Addr;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use drydock_core::error::{Error, Result};
use drydock_core::files::{read_optional, remove_optional, write_atomic};
use drydock_core::paths::NIX_BIN;
use drydock_core::process::{Cmd, Program, Runner};
use drydock_core::types::{ListenAddress, Package, Profile};

use super::Engine;
use super::app::run::Course;
use super::event::{Ending, Event};
use super::git::{GitIdentity, name_and_email};
use super::plan::{Account, Plan, Verb};
use super::toolchain::{Machine, Private, Wanted, row, switch_row, wanted, words};
use crate::model::{MacFile, pretty, unique};
use crate::remote::{Held, said_failed, toolchain_warnings};
use crate::toolchain_pin::{self, MONTHS};
use crate::toolchain_tree;
use crate::workdir::Workdir;

const TREE: &str = "toolchain";
const MARKER: &str = "toolchain.applied";
// Where the switch's output goes: it outlives a killed drydock, and holds a lock on `OUT` while
// it runs.
const OUT: &str = "toolchain.out";
const ERR: &str = "toolchain.err";

/// What a request gives of the address of the Mac's sshd.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AddressGiven {
    /// None: the file's stays.
    #[default]
    Keep,
    Set(ListenAddress),
    /// Back to the Mac's Tailscale address: the file keeps none.
    Clear,
}

/// `drydock toolchain --local`: the lists and address given in place of the file's, whose Mac it
/// is, and the file the lists are kept in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mac {
    pub profiles: Option<Vec<Profile>>,
    pub packages: Option<Vec<Package>>,
    pub address: AddressGiven,
    pub user: String,
    pub home: String,
    pub file: PathBuf,
}

impl Mac {
    /// Whose Mac this is and where its lists are kept, from `USER`, `HOME` and `XDG_CONFIG_HOME`
    /// of `env`, with no lists given.
    pub fn from_environment(env: impl Fn(&str) -> Option<OsString>) -> Result<Mac> {
        let text = |name| env(name).and_then(|v| v.into_string().ok());
        let account = (text("USER").zip(text("HOME")))
            .filter(|(user, home)| !user.is_empty() && Path::new(home).is_absolute());
        let Some((user, home)) = account else {
            return Err(Error::failure(
                "drydock cannot tell whose Mac this is: set USER, and HOME to an absolute path",
            ));
        };
        let config = (env("XDG_CONFIG_HOME").map(PathBuf::from))
            .filter(|dir| dir.is_absolute())
            .unwrap_or_else(|| Path::new(&home).join(".config"));
        Ok(Mac {
            profiles: None,
            packages: None,
            address: AddressGiven::Keep,
            user,
            file: config.join("drydock/toolchain.json"),
            home,
        })
    }
}

/// What this Mac holds of its toolchain, read with no 1Password and no network call: the file
/// of lists, what the last switch that ended well left, and git's name and email.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThisMac {
    /// Whose Mac it is and where its lists are kept, with no lists given.
    pub mac: Mac,
    /// The file's lists; the default before the first run.
    pub lists: MacFile,
    /// Whether the file of lists exists: `lists` are the default when it does not.
    pub recorded: bool,
    /// None before any switch ended well.
    pub installed: Option<Installed>,
    /// `Name <email>`, when git has both.
    pub git: Option<String>,
}

/// The last switch that ended well.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// When it ended, in this Mac's time, as "23 Dec 15:27"; `None` when it could not be read.
    pub at: Option<String>,
    /// The date of the nixpkgs in the lock beside the marker, in seconds since 1970 as
    /// `toolchain_pin::Pin` has it; `None` without a lock or a date in it.
    pub nixpkgs_date: Option<u64>,
}

struct Planned {
    plan: Plan,
    record: MacFile,
    wanted: Wanted,
    git: Option<GitIdentity>,
}

fn runs(path: &Path) -> bool {
    (path.metadata()).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

// The nix `toolchain.sh` runs: the one `DRYDOCK_NIX` names, else Nix's default profile's.
fn require_nix(runner: &Runner) -> Result<()> {
    let set = runner.program(Program::Nix);
    let nix = if set == Program::Nix.name() {
        Path::new(NIX_BIN)
    } else {
        Path::new(&set)
    };
    if runs(nix) {
        return Ok(());
    }
    Err(Error::failure(format!(
        "Nix is not installed at {}, where toolchain.sh runs it: install it from https://nixos.org/download/; or set {} to the absolute path of nix",
        nix.display(),
        Program::Nix.env_var()
    )))
}

// The switch is the running account's: root's would leave files of root's in the person's home
// and drydock's folder, which every later run trips on.
fn require_own_account(runner: &Runner, home: &str) -> Result<()> {
    let out = runner.run(Cmd::new(Program::Id).arg("-u"))?;
    let uid: u32 = (String::from_utf8_lossy(&out.stdout).trim().parse())
        .map_err(|_| Error::failure("id -u did not say which account runs drydock"))?;
    if uid == 0 {
        return Err(Error::failure(
            "drydock toolchain --local switches the toolchain of the account that runs it, never root's: run it as your own account, without sudo",
        ));
    }
    if !fs::metadata(home).is_ok_and(|m| m.uid() == uid) {
        return Err(Error::failure(format!(
            "HOME ({home}) is not a folder of the account running drydock: run drydock toolchain --local as the account whose home it is"
        )));
    }
    Ok(())
}

// The lists kept on this Mac; `None` before the first run. The error says which file and where
// in it, and an unknown field is refused, not dropped.
fn read_lists(file: &Path) -> Result<Option<MacFile>> {
    (read_optional(file)?)
        .map(|text| {
            serde_json::from_str(&text)
                .map_err(|e| Error::failure(format!("{}: {e}", file.display())))
        })
        .transpose()
}

/// `at` (a file's last change, or seconds since 1970) as "23 Dec 15:27" in this Mac's time;
/// `None` when `date` cannot say.
pub(crate) fn local_time(runner: &Runner, at: impl AsRef<OsStr>) -> Option<String> {
    let cmd = Cmd::new(Program::Date)
        .arg("-r")
        .arg(at)
        .arg("+%d %m %H:%M");
    let out = runner.run(cmd).ok().filter(|out| out.status == 0)?;
    let said = String::from_utf8_lossy(&out.stdout);
    let [day, month, time] = said.split_whitespace().collect::<Vec<_>>()[..] else {
        return None;
    };
    let day: u32 = day.parse().ok()?;
    let month = MONTHS.get(month.parse::<usize>().ok()?.checked_sub(1)?)?;
    Some(format!("{day} {month} {time}"))
}

/// What `mac` holds of its toolchain: the file of lists, the marker and the tree's lock in
/// `workdir`, git's name and email, and when the marker was written. It takes no lock and writes
/// nothing.
pub fn read_mac(runner: &Runner, workdir: &Workdir, mac: Mac) -> Result<ThisMac> {
    let lists = read_lists(&mac.file)?;
    let recorded = lists.is_some();
    let lists = lists.unwrap_or_default();
    let root = workdir.root();
    let installed = match read_optional(&root.join(MARKER))? {
        // The lock beside the marker is the one its switch installed: the marker is removed
        // before the tree is written and written again only after the switch ends well. It is
        // not checked against the marker's name, which a newer drydock's tree changes.
        Some(_) => Some(Installed {
            at: local_time(runner, root.join(MARKER)),
            nixpkgs_date: read_optional(&root.join(TREE).join(toolchain_tree::LOCK))?
                .and_then(|lock| toolchain_pin::date(lock.as_bytes())),
        }),
        None => None,
    };
    // Git's settings are only shown: one git cannot read leaves the rest of the read standing.
    let git = name_and_email(runner).ok().flatten();
    Ok(ThisMac {
        mac,
        lists,
        recorded,
        installed,
        git,
    })
}

// Written whole and readable by the person only: it is a setting they may edit.
fn write_lists(file: &Path, record: &MacFile) -> Result<()> {
    write_atomic(file, pretty(record).as_bytes(), 0o600, 0o700)
}

impl Engine<'_> {
    /// What `drydock toolchain --local` would do. It reads the file of lists, the marker and the
    /// tree's lock, main's lock (unless the engine's read of it was made already), with the profile
    /// `private` and no address in the file Tailscale, and with the profile `identity` git's name
    /// and email; it writes nothing.
    pub fn plan_mac(&self, mac: &Mac) -> Result<Plan> {
        require_own_account(self.runner, &mac.home)?;
        require_nix(self.runner)?;
        let _lock = self.workdir.lock()?;
        Ok(self.mac_plan(mac)?.plan)
    }

    /// Runs the plan made again under the lock when it is the one shown. The file's lists are
    /// written first, so a switch that fails leaves them, and the same command finishes it.
    pub fn run_mac(
        &self,
        mac: &Mac,
        shown: &Plan,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> Result<Ending> {
        emit(Event::Preparing);
        require_own_account(self.runner, &mac.home)?;
        require_nix(self.runner)?;
        let _lock = self.workdir.lock()?;
        let Planned {
            plan,
            record,
            wanted,
            git,
        } = self.mac_plan(mac)?;
        if plan != *shown {
            return Err(Error::failure(
                "the plan changed since it was shown; nothing was done: open it again",
            ));
        }
        let mut c = Course::new(emit, stop);
        // `asked` also ends the run once a step failed.
        for (at, step) in plan.steps.iter().enumerate() {
            if !c.asked() {
                break;
            }
            let mut warnings = Vec::new();
            let went = c.step(at, || match (step.verb, &git) {
                (_, Some(git)) if step.records_git() => {
                    git.set_on_mac(self.runner, Path::new(&mac.home), &self.git_scratch())
                }
                (Verb::Record, _) => write_lists(&mac.file, &record),
                (Verb::Check, _) => Ok(()),
                _ => self.switch_mac(&wanted).map(|said| warnings = said),
            });
            for message in warnings {
                c.emit(Event::Note { message });
            }
            if !went && step.verb != Verb::Record && !record.packages.is_empty() {
                c.emit(Event::Note {
                    message: format!(
                        r#"{} holds the packages {}, and a name Nix does not know fails the switch: give the right ones with drydock toolchain --local --package <name>, or edit "packages" in that file"#,
                        mac.file.display(),
                        words(record.packages.iter().map(|p| p.as_str()))
                    ),
                });
            }
        }
        Ok(c.finish())
    }

    fn mac_plan(&self, mac: &Mac) -> Result<Planned> {
        let running = File::open(self.workdir.root().join(OUT))
            .is_ok_and(|out| matches!(out.try_lock(), Err(TryLockError::WouldBlock)));
        if running {
            return Err(Error::failure(
                "a toolchain switch an earlier drydock started is still running on this Mac: run the same command again when it ends",
            ));
        }
        let held = read_lists(&mac.file)?;
        let mut record = held.clone().unwrap_or_default();
        if let Some(given) = &mac.profiles {
            record.profiles = unique(given)
                .into_iter()
                .filter(|p| *p != Profile::Base)
                .collect();
        }
        if let Some(given) = &mac.packages {
            record.packages = unique(given);
        }
        match mac.address {
            AddressGiven::Keep => {}
            AddressGiven::Set(address) => record.address = Some(address),
            AddressGiven::Clear => record.address = None,
        }
        let profiles = unique(&[&[Profile::Base][..], &record.profiles].concat());
        let git = GitIdentity::of(self.runner, &profiles)?;
        let private = if profiles.contains(&Profile::Private) {
            let address = match record.address {
                Some(address) => address.into(),
                None => self.mac_address()?.into(),
            };
            Some(Private {
                address,
                port: record.port,
                forwards: record.forwards.clone(),
            })
        } else {
            None
        };
        let machine = Machine {
            user: &mac.user,
            home: &mac.home,
            private,
        };
        let applied = match read_optional(&self.workdir.root().join(MARKER))? {
            Some(marker) => {
                let lock = self.workdir.root().join(TREE).join(toolchain_tree::LOCK);
                Held::new(marker, read_optional(&lock)?.map(String::into_bytes))
            }
            None => Held::default(),
        };
        let chosen = self.main_pin.chosen(self.runner, applied.lock.as_deref())?;
        let wanted = wanted(profiles, &record.packages, &machine, chosen)?;
        let mut steps = Vec::new();
        if held.as_ref() != Some(&record) {
            steps.push(row(
                Account::Mac,
                Verb::Record,
                format!("lists: {}", mac.file.display()),
            ));
        }
        steps.extend(git.as_ref().map(|git| git.row(Account::Mac)));
        steps.push(switch_row(Account::Mac, &applied, &wanted));
        Ok(Planned {
            plan: Plan {
                title: "Toolchain of this Mac".to_owned(),
                steps,
            },
            record,
            wanted,
            git,
        })
    }

    // The address Tailscale gave this Mac: the one the profile `private` listens on.
    fn mac_address(&self) -> Result<Ipv4Addr> {
        if !self.runner.can_start(Program::Tailscale) {
            return Err(Error::failure(format!(
                "the profile private needs the Tailscale app and its command \"tailscale\" on drydock's PATH (https://tailscale.com/download/mac, then turn on its command line in the app's settings); or set {} to where it is",
                Program::Tailscale.env_var()
            )));
        }
        let out = self
            .runner
            .run(Cmd::new(Program::Tailscale).args(["ip", "-4"]))?;
        let said = String::from_utf8_lossy(&out.stdout);
        let address = (said.lines().next().map(str::trim))
            .filter(|_| out.status == 0)
            .and_then(|line| line.parse::<Ipv4Addr>().ok())
            .ok_or_else(|| {
                Error::failure(
                    "Tailscale gave no address of this Mac: sign in to the Tailscale app, then run again",
                )
            })?;
        // Tailscale's own addresses are 100.64.0.0/10: anything else is not this Mac's private one.
        let [first, second, ..] = address.octets();
        if first != 100 || second & 0xc0 != 64 {
            return Err(Error::failure(format!(
                "Tailscale gave {address}, which is not one of Tailscale's addresses (100.64.0.0/10): the profile private listens on this Mac's Tailscale address only"
            )));
        }
        Ok(address)
    }

    // The marker goes before the tree is written and comes back only once `toolchain.sh` ended
    // well, so a switch that failed or was cut is never taken for done. The switch is detached:
    // a killed drydock leaves it running, and a later plan or run refuses until it ends. Gives
    // the warnings of a switch that ended well.
    fn switch_mac(&self, wanted: &Wanted) -> Result<Vec<String>> {
        let root = self.workdir.root();
        let (tree, marker) = (root.join(TREE), root.join(MARKER));
        remove_optional(&marker)?;
        match fs::remove_dir_all(&tree) {
            Err(e) if e.kind() != ErrorKind::NotFound => {
                return Err(Error::failure(format!(
                    "cannot remove {}: {e}",
                    tree.display()
                )));
            }
            _ => {}
        }
        for file in wanted.files() {
            write_atomic(&tree.join(file.path), file.bytes, file.mode, 0o700)?;
        }
        let switch = Cmd::new(Program::Sh)
            .arg(tree.join("toolchain.sh"))
            .detached(root.join(OUT), root.join(ERR));
        let out = self.runner.run(switch)?;
        if out.status != 0 {
            return Err(said_failed("the toolchain switch failed", out.status, &out));
        }
        write_atomic(&marker, wanted.marker().as_bytes(), 0o600, 0o700)?;
        Ok(toolchain_warnings(&out.stderr))
    }
}
