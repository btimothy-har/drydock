//! The pin a toolchain is switched with: the lock of nixpkgs, Home Manager and the agents'
//! nixpkgs on the repository's main, read once for a plan and its run and taken only when it pins
//! the same inputs as the lock this program carries, each at a full revision with its hash, and
//! none newer than its hold. Else the newer of the lock the machine holds and the carried one,
//! with the reason.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use drydock_core::error::Result;
use drydock_core::process::{Cmd, Program, Runner};
use serde_json::Value;

use crate::tailscale_pin::{self, TailscalePin};
use crate::toolchain_tree;

// Where main's files are read.
const MAIN: &str = "https://raw.githubusercontent.com/btimothy-har/drydock/main/";
const LOCK: &str = "toolchain/flake.lock";

// How long ago an input must have been committed for a pin to be taken: a day for the agents'
// faster channel, so they know new models soon, and 3 days for the rest.
fn hold(input: &str) -> u64 {
    if input == "nixpkgs-agents" {
        86400
    } else {
        3 * 86400
    }
}

// What may differ between two locks of the same inputs.
const PINNED: [&str; 3] = ["rev", "narHash", "lastModified"];

/// A lock, and the date of its nixpkgs: when the packages it installs were committed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pin {
    pub(crate) bytes: Vec<u8>,
    pub(crate) date: u64,
}

/// What the read of main found.
#[derive(Debug, Clone)]
enum Read {
    Accepted(Pin),
    Unreachable,
    Refused(&'static str),
}

/// The pin a switch is given, and why it is not main's when it is not.
pub(crate) struct Chosen {
    pub(crate) pin: Pin,
    pub(crate) note: Option<String>,
}

// The lock without what pins each input: what says which inputs they are.
fn inputs(lock: &Value) -> Value {
    let mut lock = lock.clone();
    if let Some(nodes) = lock.get_mut("nodes").and_then(Value::as_object_mut) {
        for node in nodes.values_mut() {
            if let Some(locked) = node.get_mut("locked").and_then(Value::as_object_mut) {
                for field in PINNED {
                    locked.remove(field);
                }
            }
        }
    }
    lock
}

fn nixpkgs_date(lock: &Value) -> Option<u64> {
    lock["nodes"]["nixpkgs"]["locked"]["lastModified"].as_u64()
}

/// `candidate` as a pin when it locks the inputs of `carried`, each at a full revision with its
/// hash and committed at least its hold before `now`; else why not.
fn accept(candidate: &[u8], carried: &[u8], now: u64) -> Result<Pin, &'static str> {
    let lock: Value = serde_json::from_slice(candidate)
        .ok()
        .filter(Value::is_object)
        .ok_or("it is not a lock")?;
    let carried: Value = serde_json::from_slice(carried).expect("build.rs carries a lock");
    if inputs(&lock) != inputs(&carried) {
        return Err("its inputs are not drydock's");
    }
    let pinned: Vec<(&String, &Value)> = (lock["nodes"].as_object().into_iter())
        .flat_map(|nodes| nodes.iter())
        .filter_map(|(input, node)| Some((input, node.get("locked")?)))
        .collect();
    let full = |(_, locked): &(&String, &Value)| {
        let rev = locked["rev"].as_str().unwrap_or_default();
        let hash = locked["narHash"].as_str().unwrap_or_default();
        rev.len() == 40
            && rev
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && hash.len() > "sha256-".len()
            && hash.starts_with("sha256-")
            && locked["lastModified"].is_u64()
    };
    if !pinned.iter().all(full) {
        return Err("an input lacks a full revision, hash or date");
    }
    if (pinned.iter()).any(|(input, locked)| {
        locked["lastModified"].as_u64() > Some(now.saturating_sub(hold(input)))
    }) {
        return Err("an input is newer than its hold (3 days, 1 for the agents' nixpkgs)");
    }
    Ok(Pin {
        bytes: candidate.to_vec(),
        date: nixpkgs_date(&lock).expect("the carried lock pins nixpkgs"),
    })
}

/// Main's pin when it was accepted; else the newer of the machine's `held` lock, when it would be
/// accepted, and the carried one, the held one on a tie.
fn choose(main: &Read, held: Option<&[u8]>, now: u64) -> Chosen {
    let why = match main {
        Read::Accepted(pin) => {
            return Chosen {
                pin: pin.clone(),
                note: None,
            };
        }
        Read::Unreachable => "main could not be reached".to_owned(),
        Read::Refused(reason) => format!("main's pin was refused ({reason})"),
    };
    let carried = toolchain_tree::lock();
    let carried = Pin {
        bytes: carried.to_vec(),
        date: date(carried).expect("the carried lock pins nixpkgs"),
    };
    let pin = match held.and_then(|held| accept(held, &carried.bytes, now).ok()) {
        Some(held) if held.date >= carried.date => held,
        _ => carried,
    };
    Chosen {
        pin,
        note: Some(format!("{why}: kept the newest known")),
    }
}

/// The month names, from January.
pub(crate) const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The day and month of `seconds` since 1970 in UTC, as "17 Dec".
pub fn date_of(seconds: u64) -> String {
    // Days to a civil date, with years starting in March so the leap day ends one
    // (https://howardhinnant.github.io/date_algorithms.html, civil_from_days).
    let z = seconds / 86400 + 719_468;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = (mp + 2) % 12;
    format!("{day} {}", MONTHS[month as usize])
}

/// The date of the nixpkgs a lock pins, when it is a lock that pins one.
pub(crate) fn date(lock: &[u8]) -> Option<u64> {
    nixpkgs_date(&serde_json::from_slice(lock).ok()?)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// The file at `path` on main; `None` when it could not be read.
fn read_main(runner: &Runner, path: &str) -> Result<Option<Vec<u8>>> {
    // `--disable` first: curl reads no ~/.curlrc of the person. No `--location`: a captive
    // portal's redirect leaves a body that is no pin.
    let cmd = Cmd::new(Program::Curl)
        .arg("--disable")
        .args(["--silent", "--fail", "--proto", "=https"])
        .args(["--max-time", "20", "--max-filesize", "1000000"])
        .arg(format!("{MAIN}{path}"));
    let out = runner.run(cmd)?;
    Ok((out.status == 0).then_some(out.stdout))
}

/// One read of each of main's pins, which a plan and its run share: clones share it (the command line's one
/// engine for its run, the screen's for a plan and the run that follows it).
/// A read that did not end (cancelled, or curl that cannot start) is not kept.
#[derive(Clone, Default)]
pub struct MainPin {
    toolchain: Arc<Mutex<Option<Read>>>,
    tailscale: Arc<Mutex<Option<TailscalePin>>>,
}

impl MainPin {
    fn read(&self, runner: &Runner) -> Result<Read> {
        let mut kept = (self.toolchain.lock()).unwrap_or_else(PoisonError::into_inner);
        if let Some(read) = &*kept {
            return Ok(read.clone());
        }
        let read = match read_main(runner, LOCK)? {
            None => Read::Unreachable,
            Some(lock) => match accept(&lock, toolchain_tree::lock(), now()) {
                Ok(pin) => Read::Accepted(pin),
                Err(reason) => Read::Refused(reason),
            },
        };
        *kept = Some(read.clone());
        Ok(read)
    }

    /// The Tailscale a server is moved to.
    pub(crate) fn tailscale(&self, runner: &Runner) -> Result<TailscalePin> {
        let mut kept = (self.tailscale.lock()).unwrap_or_else(PoisonError::into_inner);
        if let Some(pin) = &*kept {
            return Ok(pin.clone());
        }
        let pin = tailscale_pin::choose(read_main(runner, tailscale_pin::PINS)?, now());
        *kept = Some(pin.clone());
        Ok(pin)
    }

    /// The pin to switch a machine that holds `held` (the lock of its last switch that ended well).
    pub(crate) fn chosen(&self, runner: &Runner, held: Option<&[u8]>) -> Result<Chosen> {
        Ok(choose(&self.read(runner)?, held, now()))
    }
}
