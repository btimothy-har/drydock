//! `drydock toolchain`: the words it takes, and the repeated `--profile` and `--package` that it
//! and `drydock server new` take. The plan, the question and the run are `server::drive`'s.

use drydock_core::cli::{Spec, parse as read};
use drydock_core::error::{Error, Result};
use drydock_core::types::{Package, Profile, ServerName};

use super::server::Request;
use crate::engine::Action;

const USAGE: &str = "usage: drydock toolchain <server> [--profile <profile>]... [--package <name>]... [--dry-run] [--yes] [--json]";

const OPTIONS: Spec = Spec {
    flags: &["dry-run", "yes", "json"],
    valued: &[],
    positionals: 0..=usize::MAX,
};

/// A command line that is accepted: nothing has been read or touched to accept it.
pub fn parse(args: &[String]) -> Result<Request> {
    let Lists {
        rest,
        profiles,
        packages,
    } = lists(&OPTIONS, args)?;
    let parsed = read(&OPTIONS, rest.into_iter())?;
    let [server] = parsed.positionals.as_slice() else {
        return Err(Error::usage(USAGE));
    };
    Ok(Request {
        action: Action::Toolchain {
            server: ServerName::try_from(server.clone()).map_err(Error::usage)?,
            profiles,
            packages,
        },
        dry_run: parsed.flags.contains("dry-run"),
        yes: parsed.flags.contains("yes"),
        json: parsed.flags.contains("json"),
    })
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
