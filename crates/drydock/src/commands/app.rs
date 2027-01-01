//! `drydock app add`, `address`, `remove` and `secrets`: the words they take. The plan, the
//! question and the run are `server::drive`'s, as for `drydock server new`.

use std::collections::BTreeMap;

use drydock_core::cli::{Spec, parse as read};
use drydock_core::error::{Error, Result};
use drydock_core::types::{AppName, Hostname, Port, ServerName, ServiceName};

use super::server::Request;
use crate::engine::{Action, At};

const USAGE: &str = "usage: drydock app add <server> <app> [--port <port>] [--private] [--public <domain>] [--dry-run] [--yes] [--json]\n       drydock app address <server> <app> [--private] [--public <domain>] [--dry-run] [--yes] [--json]\n       drydock app remove <server> <app> [--purge] [--dry-run] [--yes] [--json]\n       drydock app secrets <server> <app> [--dry-run] [--yes] [--json]";

const OPTIONS: Spec = Spec {
    flags: &["dry-run", "yes", "json", "purge", "private"],
    valued: &["port", "public"],
    positionals: 0..=usize::MAX,
};

/// A command line that is accepted: nothing has been read or touched to accept it.
pub fn parse(args: &[String]) -> Result<Request> {
    let parsed = read(&OPTIONS, args.iter().cloned())?;
    let [command, server, app] = parsed.positionals.as_slice() else {
        return Err(Error::usage(USAGE));
    };
    let server = ServerName::try_from(server.clone()).map_err(Error::usage)?;
    let app = AppName::try_from(app.clone()).map_err(Error::usage)?;
    let option = |name: &str| parsed.values.get(name);
    let purge = parsed.flags.contains("purge");
    let names_no_address = !parsed.flags.contains("private")
        && ["port", "public"].iter().all(|name| option(name).is_none());
    let private = parsed.flags.contains("private");
    let public = option("public")
        .map(|domain| Hostname::try_from(format!("{app}.{domain}")).map_err(Error::usage))
        .transpose()?;
    let action = match command.as_str() {
        "add" if !purge => Action::AddApp {
            server,
            port: option("port")
                .map(|port| {
                    let number = port
                        .parse::<u32>()
                        .map_err(|_| Error::usage("--port must be a number"))?;
                    Port::try_from(number).map_err(Error::usage)
                })
                .transpose()?,
            private: private
                .then(|| ServiceName::try_from(app.as_str().to_owned()).map_err(Error::usage))
                .transpose()?,
            public,
            app,
        },
        // The addresses it names are those the app then has: none is no address at all.
        "address" if !purge && option("port").is_none() && !names_no_address => Action::SwitchApp {
            server,
            app,
            own: Some(At { private, public }),
            services: BTreeMap::new(),
        },
        "remove" if names_no_address => Action::RemoveApp { server, app, purge },
        "secrets" if names_no_address && !purge => Action::Secrets { server, app },
        _ => return Err(Error::usage(USAGE)),
    };
    Ok(Request {
        action,
        dry_run: parsed.flags.contains("dry-run"),
        yes: parsed.flags.contains("yes"),
        json: parsed.flags.contains("json"),
    })
}
