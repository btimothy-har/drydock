//! `drydock toolchain`: the words it takes, and the repeated `--profile` and `--package` that it
//! and `drydock server new` take. The plan, the question and the run are `server::drive`'s.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt::Display;

use drydock_core::cli::parse as read;
use drydock_core::error::{Error, Result};
use drydock_core::types::{Package, Profile, ServerName};

use super::describe::Known;
use super::help::usage;
use super::server::{Order, Request, Yes};
use crate::engine::event::{Ending, Event};
use crate::engine::plan::Plan;
use crate::engine::{Action, Engine, Mac};

/// A server's toolchain, or this Mac's.
#[derive(Debug, PartialEq, Eq)]
pub enum Toolchain {
    Server(Request),
    Mac(Request<Mac>),
}

/// A command line that is accepted: nothing has been read or touched to accept it but `HOME`,
/// `USER` and `XDG_CONFIG_HOME` of `env`, which name whose Mac it is and where its lists are kept.
pub fn parse(args: &[String], env: impl Fn(&str) -> Option<OsString>) -> Result<Toolchain> {
    let known = Known::of("toolchain");
    let lists = lists(&known, args)?;
    let (profiles, packages) = (lists.profiles()?, lists.packages()?);
    let parsed = read(&known.spec(), lists.rest.into_iter())?;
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
            let mac = Mac::from_environment(env)?;
            Ok(Toolchain::Mac(Request {
                action: Mac {
                    profiles,
                    packages,
                    ..mac
                },
                dry_run,
                yes,
                json,
            }))
        }
        _ => Err(usage("toolchain", args)),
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

/// A command line without the flags that may be given more than once, and what each was given:
/// nothing for one that was not.
pub(super) struct Lists {
    pub(super) rest: Vec<String>,
    given: BTreeMap<&'static str, Vec<String>>,
}

impl Lists {
    pub(super) fn profiles(&self) -> Result<Option<Vec<Profile>>> {
        self.list("profile")
    }

    pub(super) fn packages(&self) -> Result<Option<Vec<Package>>> {
        self.list("package")
    }

    fn list<T: TryFrom<String, Error = String>>(&self, flag: &str) -> Result<Option<Vec<T>>> {
        let read = |word: &String| T::try_from(word.clone()).map_err(Error::usage);
        (self.given.get(flag))
            .map(|words| words.iter().map(read).collect())
            .transpose()
    }
}

/// Takes the lists out of `args`, read with the flags of `known` as the shared command line reads
/// them: the value of one of its valued options and every word after `--` are left as they are.
/// Each list may be given more than once, which the shared command line refuses of an option.
pub(super) fn lists(known: &Known, args: &[String]) -> Result<Lists> {
    let mut taken = Lists {
        rest: Vec::new(),
        given: BTreeMap::new(),
    };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let named = |names: &[&'static str]| {
            let name = arg.strip_prefix("--")?;
            names.iter().copied().find(|known| *known == name)
        };
        if let Some(list) = named(&known.many) {
            let value =
                (args.next()).ok_or_else(|| Error::usage(format!("{arg} needs a value")))?;
            taken.given.entry(list).or_default().push(value.clone());
            continue;
        }
        taken.rest.push(arg.clone());
        if arg == "--" {
            taken.rest.extend(args.cloned());
            break;
        }
        if named(&known.valued).is_some() {
            taken.rest.extend(args.next().cloned());
        }
    }
    Ok(taken)
}
