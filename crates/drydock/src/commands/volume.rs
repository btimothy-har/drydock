//! `drydock storage new|attach|grow|move|destroy|list`: the words they take, and the volumes as
//! `list` prints them. The plan, the question and the run of the others are `server::drive`'s.

use std::fmt::Display;
use std::io::Write;

use drydock_core::cli::{Spec, parse as read};
use drydock_core::error::{Error, Result};
use drydock_core::types::{ServerName, VolumeKind, VolumeName};

use super::server::{Order, Request, Yes};
use crate::engine::event::{Ending, Event};
use crate::engine::plan::Plan;
use crate::engine::{Engine, VolumeAction};
use crate::store::{Store, Want};
use crate::tofu::volume::kind_word;

const USAGE: &str = "usage: drydock storage new <name> <GB> [--standard] [--dry-run] [--yes] [--json]\n       drydock storage attach <name> <server> [--dry-run] [--yes] [--json]\n       drydock storage grow <name> <GB> [--dry-run] [--yes] [--json]\n       drydock storage move <old> <new> [--dry-run] [--yes] [--json]\n       drydock storage destroy <name> [--dry-run] [--json]\n       drydock storage list";

const OPTIONS: Spec = Spec {
    flags: &["dry-run", "yes", "json", "standard"],
    valued: &[],
    positionals: 0..=usize::MAX,
};

/// A command line that is accepted: nothing has been read or touched to accept it.
#[derive(Debug, PartialEq, Eq)]
pub enum Storage {
    Change(Request<VolumeAction>),
    List,
}

pub fn parse(args: &[String]) -> Result<Storage> {
    let parsed = read(&OPTIONS, args.iter().cloned())?;
    let flag = |name: &str| parsed.flags.contains(name);
    let volume = |word: &str| VolumeName::try_from(word.to_owned()).map_err(Error::usage);
    let size = |word: &str| {
        word.parse::<u32>()
            .ok()
            .filter(|gb| *gb > 0)
            .ok_or_else(|| {
                Error::usage(format!("the size is a whole number of GB, not \"{word}\""))
            })
    };
    let words: Vec<&str> = parsed.positionals.iter().map(String::as_str).collect();
    let action = match words.as_slice() {
        ["list"] if parsed.flags.is_empty() => return Ok(Storage::List),
        ["new", name, gb] => VolumeAction::New {
            name: volume(name)?,
            size_gb: size(gb)?,
            kind: if flag("standard") {
                VolumeKind::Standard
            } else {
                VolumeKind::Performance
            },
        },
        _ if flag("standard") => return Err(Error::usage(USAGE)),
        ["attach", name, server] => VolumeAction::Attach {
            name: volume(name)?,
            server: ServerName::try_from((*server).to_owned()).map_err(Error::usage)?,
        },
        ["grow", name, gb] => VolumeAction::Grow {
            name: volume(name)?,
            size_gb: size(gb)?,
        },
        ["move", old, new] => VolumeAction::Move {
            name: volume(old)?,
            to: volume(new)?,
        },
        ["destroy", name] => VolumeAction::Destroy {
            name: volume(name)?,
        },
        _ => return Err(Error::usage(USAGE)),
    };
    Ok(Storage::Change(Request {
        action,
        dry_run: flag("dry-run"),
        yes: flag("yes"),
        json: flag("json"),
    }))
}

impl Order for VolumeAction {
    fn plan(&self, engine: &Engine) -> Result<Plan> {
        engine.plan_volume(self)
    }

    fn run(
        &self,
        engine: &Engine,
        shown: &Plan,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> Result<Ending> {
        engine.run_volume(self, shown, emit, stop)
    }

    fn subject(&self) -> &dyn Display {
        self.name()
    }

    fn yes(&self) -> Yes<'_> {
        match self {
            VolumeAction::Destroy { name } => Yes::NameTyped(name.as_str()),
            VolumeAction::New { .. }
            | VolumeAction::Attach { .. }
            | VolumeAction::Grow { .. }
            | VolumeAction::Move { .. }
            | VolumeAction::Free { .. } => Yes::Asked,
        }
    }
}

/// Every volume 1Password holds, one line each: its name, size, kind, and the server it is
/// attached to or `free`. Read from the items' fields alone: no state and no account is read.
pub fn list(store: &dyn Store, out: &mut impl Write) -> Result<()> {
    let volumes = store.load(&Want::default())?.volumes;
    let lines: Vec<String> = if volumes.is_empty() {
        vec!["no volumes".to_owned()]
    } else {
        let width = volumes.keys().map(|v| v.as_str().len()).max().unwrap_or(0);
        volumes
            .iter()
            .map(|(name, row)| {
                let volume = &row.record;
                let on = volume.holder().unwrap_or_else(|| "free".to_owned());
                format!(
                    "{:<width$}  {:>5} GB  {:<11}  {on}",
                    name.as_str(),
                    volume.size_gb,
                    kind_word(volume.kind)
                )
            })
            .collect()
    };
    writeln!(out, "{}", lines.join("\n"))
        .map_err(|e| Error::failure(format!("cannot write the output: {e}")))
}
