//! `drydock toolchain`: the words it takes, and the repeated `--profile` and `--package` that it
//! and `drydock server new` take. The plan, the question and the run are `server::drive`'s.

use std::ffi::OsString;
use std::fmt::Display;
use std::path::{Path, PathBuf};

use drydock_core::cli::{Spec, parse as read};
use drydock_core::error::{Error, Result};
use drydock_core::types::{Package, Profile, ServerName};

use super::server::{Order, Request, Yes};
use crate::engine::event::{Ending, Event};
use crate::engine::plan::Plan;
use crate::engine::{Action, Engine, Mac};

const USAGE: &str = "usage: drydock toolchain (<server> | --local) [--profile <profile>]... [--package <name>]... [--dry-run] [--yes] [--json]";

const OPTIONS: Spec = Spec {
    flags: &["local", "dry-run", "yes", "json"],
    valued: &[],
    positionals: 0..=usize::MAX,
};

/// A server's toolchain, or this Mac's.
#[derive(Debug, PartialEq, Eq)]
pub enum Toolchain {
    Server(Request),
    Mac(Request<Mac>),
}

/// A command line that is accepted: nothing has been read or touched to accept it but `HOME`,
/// `USER` and `XDG_CONFIG_HOME` of `env`, which name whose Mac it is and where its lists are kept.
pub fn parse(args: &[String], env: impl Fn(&str) -> Option<OsString>) -> Result<Toolchain> {
    let Lists {
        rest,
        profiles,
        packages,
    } = lists(&OPTIONS, args)?;
    let parsed = read(&OPTIONS, rest.into_iter())?;
    let flag = |name| parsed.flags.contains(name);
    let (dry_run, yes, json) = (flag("dry-run"), flag("yes"), flag("json"));
    match (flag("local"), parsed.positionals.as_slice()) {
        (false, [server]) => Ok(Toolchain::Server(Request {
            action: Action::Toolchain {
                server: ServerName::try_from(server.clone()).map_err(Error::usage)?,
                profiles,
                packages,
            },
            dry_run,
            yes,
            json,
        })),
        (true, []) => {
            let text = |name| env(name).and_then(|v| v.into_string().ok());
            let account = (text("USER").zip(text("HOME")))
                .filter(|(user, home)| !user.is_empty() && Path::new(home).is_absolute());
            let Some((user, home)) = account else {
                return Err(Error::failure(
                    "drydock cannot tell whose Mac this is: set USER, and HOME to an absolute path",
                ));
            };
            let config = (text("XDG_CONFIG_HOME").map(PathBuf::from))
                .filter(|dir| dir.is_absolute())
                .unwrap_or_else(|| Path::new(&home).join(".config"));
            Ok(Toolchain::Mac(Request {
                action: Mac {
                    profiles,
                    packages,
                    user,
                    file: config.join("drydock/toolchain.json"),
                    home,
                },
                dry_run,
                yes,
                json,
            }))
        }
        _ => Err(Error::usage(USAGE)),
    }
}

impl Order for Mac {
    fn plan(&self, engine: &Engine) -> Result<Plan> {
        engine.plan_mac(self)
    }

    fn run(
        &self,
        engine: &Engine,
        shown: &Plan,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> Result<Ending> {
        engine.run_mac(self, shown, emit, stop)
    }

    fn subject(&self) -> &dyn Display {
        &"this Mac"
    }

    fn yes(&self) -> Yes<'_> {
        Yes::Asked
    }

    fn reads_the_operator_item(&self) -> bool {
        false
    }
}

/// A command line without each `--profile <profile>` and `--package <name>`, and what those
/// gave; `None` for an option not given.
pub(super) struct Lists {
    pub(super) rest: Vec<String>,
    pub(super) profiles: Option<Vec<Profile>>,
    pub(super) packages: Option<Vec<Package>>,
}

/// Takes the lists out of `args`, read with `spec` as the shared command line reads them: the
/// value of one of its valued options and every word after `--` are left as they are. Each list
/// may be given more than once, which the shared command line refuses of an option.
pub(super) fn lists(spec: &Spec, args: &[String]) -> Result<Lists> {
    let mut taken = Lists {
        rest: Vec::new(),
        profiles: None,
        packages: None,
    };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let option = arg.as_str();
        if !matches!(option, "--profile" | "--package") {
            taken.rest.push(arg.clone());
            if option == "--" {
                taken.rest.extend(args.cloned());
                break;
            }
            if option
                .strip_prefix("--")
                .is_some_and(|name| spec.valued.contains(&name))
            {
                taken.rest.extend(args.next().cloned());
            }
            continue;
        }
        let value = args
            .next()
            .ok_or_else(|| Error::usage(format!("{option} needs a value")))?
            .clone();
        match option {
            "--profile" => taken
                .profiles
                .get_or_insert_default()
                .push(Profile::try_from(value).map_err(Error::usage)?),
            _ => taken
                .packages
                .get_or_insert_default()
                .push(Package::try_from(value).map_err(Error::usage)?),
        }
    }
    Ok(taken)
}
