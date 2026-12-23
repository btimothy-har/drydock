//! `drydock toolchain --mac`: the toolchain of the person's own account on this Mac. Its record
//! is the item `mac <name>`, named by the Mac's local host name; the tree is written to
//! drydock's folder and switched there by the same
//! `toolchain.sh` a server runs, and the marker beside it says what the last switch that ended
//! well left. With the profile `private`, the Mac's own address is read from Tailscale at each
//! plan and never kept in 1Password.

use std::fs::{self, File, TryLockError};
use std::io::ErrorKind;
use std::net::Ipv4Addr;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

use drydock_core::error::{Error, Result};
use drydock_core::files::{read_optional, remove_optional, write_atomic};
use drydock_core::paths::NIX_BIN;
use drydock_core::process::{Cmd, Program, Runner};
use drydock_core::types::{MacName, Package, Profile};

use super::Engine;
use super::app::run::Course;
use super::event::{Ending, Event};
use super::plan::{Account, PERSONAL, Plan, Verb};
use super::toolchain::{FILL_IN, Machine, Private, Wanted, row, switch_row, unique, wanted, words};
use crate::model::MacFile;
use crate::remote::{said_failed, toolchain_warnings};
use crate::store::Want;

const TREE: &str = "toolchain";
const MARKER: &str = "toolchain.applied";
// Where the switch's output goes: it outlives a killed drydock, and holds a lock on `OUT` while
// it runs.
const OUT: &str = "toolchain.out";
const ERR: &str = "toolchain.err";
/// Where the 1Password app keeps the helper identity.nix has git sign commits with.
pub(super) const SIGNING_HELPER: &str = "/Applications/1Password.app/Contents/MacOS/op-ssh-sign";

/// `drydock toolchain --mac`: the lists given in place of the item's, and whose Mac it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mac {
    pub profiles: Option<Vec<Profile>>,
    pub packages: Option<Vec<Package>>,
    pub user: String,
    pub home: String,
}

enum Planned {
    // The profile `identity` finds no item `personal`: the plan only makes it empty.
    Personal(Plan),
    Switch {
        plan: Plan,
        name: MacName,
        record: Box<MacFile>,
        wanted: Wanted,
    },
}

impl Planned {
    fn plan(&self) -> &Plan {
        match self {
            Planned::Personal(plan) | Planned::Switch { plan, .. } => plan,
        }
    }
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
            "drydock toolchain --mac switches the toolchain of the account that runs it, never root's: run it as your own account, without sudo",
        ));
    }
    if !fs::metadata(home).is_ok_and(|m| m.uid() == uid) {
        return Err(Error::failure(format!(
            "HOME ({home}) is not a folder of the account running drydock: run drydock toolchain --mac as the account whose home it is"
        )));
    }
    Ok(())
}

impl Engine<'_> {
    /// What `drydock toolchain --mac` would do. It reads the store, the marker and, with the
    /// profile `private`, Tailscale; it writes nothing.
    pub fn plan_mac(&self, mac: &Mac) -> Result<Plan> {
        require_own_account(self.runner, &mac.home)?;
        require_nix(self.runner)?;
        let _lock = self.workdir.lock()?;
        Ok(self.mac_plan(mac)?.plan().clone())
    }

    /// Runs the plan made again under the lock when it is the one shown. The item's lists are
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
        let planned = self.mac_plan(mac)?;
        if planned.plan() != shown {
            return Err(Error::failure(
                "the plan changed since it was shown; nothing was done: open it again",
            ));
        }
        let mut c = Course::new(emit, stop);
        match &planned {
            Planned::Personal(_) => {
                if c.asked() && c.step(0, || self.store.make_personal()) {
                    c.emit(Event::Note {
                        message: format!(
                            r#"{FILL_IN} (and "signing key", the public key your commits are signed with, to sign them on this Mac), then run the same command again"#
                        ),
                    });
                    c.stop_here();
                }
            }
            Planned::Switch {
                plan,
                name,
                record,
                wanted,
            } => {
                // `asked` also ends the run once a step failed.
                for (at, step) in plan.steps.iter().enumerate() {
                    if !c.asked() {
                        break;
                    }
                    let mut warnings = Vec::new();
                    let went = c.step(at, || match step.verb {
                        Verb::Record => self.store.write_mac(name, record),
                        Verb::Check => Ok(()),
                        _ => self.switch_mac(wanted).map(|said| warnings = said),
                    });
                    for message in warnings {
                        c.emit(Event::Note { message });
                    }
                    if !went && step.verb != Verb::Record && !record.packages.is_empty() {
                        c.emit(Event::Note {
                            message: format!(
                                r#"the item mac {name} holds the packages {}, and a name Nix does not know fails the switch: give the right ones with drydock toolchain --mac --package <name>, or edit "packages" in the section "machine" of the item "mac {name}""#,
                                words(record.packages.iter().map(|p| p.as_str()))
                            ),
                        });
                    }
                }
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
        let name = self.mac_name()?;
        let held = self.store.load(&Want {
            mac: Some(name.clone()),
            ..Want::default()
        })?;
        if let Some(MacFile {
            refused: Some(refused),
            ..
        }) = &held.mac
        {
            return Err(Error::failure(format!(
                "{refused}: correct the field in 1Password and run again"
            )));
        }
        let mut record = held.mac.clone().unwrap_or_default();
        if let Some(given) = &mac.profiles {
            record.profiles = unique(given)
                .into_iter()
                .filter(|p| *p != Profile::Base)
                .collect();
        }
        if let Some(given) = &mac.packages {
            record.packages = unique(given);
        }
        let profiles = unique(&[&[Profile::Base][..], &record.profiles].concat());
        if profiles.contains(&Profile::Identity) && held.personal.is_none() {
            return Ok(Planned::Personal(Plan {
                title: "Item personal for this Mac".to_owned(),
                steps: vec![row(Account::OnePassword, Verb::Create, PERSONAL.to_owned())],
            }));
        }
        let private = if profiles.contains(&Profile::Private) {
            Some(Private {
                address: self.mac_address()?,
                port: record.port,
                forwards: record.forwards.clone(),
            })
        } else {
            None
        };
        let machine = Machine {
            user: &mac.user,
            home: &mac.home,
            signs: true,
            private,
        };
        let signs = profiles.contains(&Profile::Identity)
            && (held.personal.as_ref()).is_some_and(|p| p.signing_key.is_some());
        let wanted = wanted(profiles, &record.packages, held.personal.as_ref(), &machine)?;
        // A switch that turns signing on without the helper ends done, and every commit fails.
        if signs && !runs(&self.signing_helper) {
            return Err(Error::failure(format!(
                r#"commits on this Mac are signed with the 1Password app's helper {}, which is not there: install the 1Password app (https://1password.com/downloads/mac) in /Applications, or remove "signing key" from the item "personal""#,
                self.signing_helper.display()
            )));
        }
        let mut steps = Vec::new();
        if (held.mac.as_ref())
            .is_none_or(|h| (&h.profiles, &h.packages) != (&record.profiles, &record.packages))
        {
            steps.push(row(
                Account::OnePassword,
                Verb::Record,
                format!("item: mac {name}"),
            ));
        }
        let marker = read_optional(&self.workdir.root().join(MARKER))?.unwrap_or_default();
        steps.push(switch_row(Account::Mac, &marker, &wanted));
        Ok(Planned::Switch {
            plan: Plan {
                title: format!("Toolchain of the Mac {name}"),
                steps,
            },
            name,
            record: Box::new(record),
            wanted,
        })
    }

    // The Mac's local host name, which titles its item: lowercase, so a change of capitals is no
    // other Mac.
    fn mac_name(&self) -> Result<MacName> {
        let out = self
            .runner
            .run(Cmd::new(Program::Scutil).args(["--get", "LocalHostName"]))?;
        let said = String::from_utf8_lossy(&out.stdout).trim().to_lowercase();
        if out.status != 0 || said.is_empty() {
            return Err(Error::failure(
                "scutil gave no local host name of this Mac: set one in System Settings, General, Sharing, then run again",
            ));
        }
        MacName::try_from(said).map_err(|why| {
            Error::failure(format!(
                "{why}: change this Mac's local host name in System Settings, General, Sharing, then run again"
            ))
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
