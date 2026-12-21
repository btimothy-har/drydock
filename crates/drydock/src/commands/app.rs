//! `drydock app add` and `drydock app remove`: the words they take. The plan, the question and
//! the run are `server::drive`'s, as for `drydock server new`.

use drydock_core::cli::{Spec, parse as read};
use drydock_core::error::{Error, Result};
use drydock_core::types::{AppName, Hostname, Port, ServerName, ServiceName};

use super::server::Request;
use crate::engine::Action;

const USAGE: &str = "usage: drydock app add <server> <app> [--port <port>] [--private <name>] [--public <host>] [--dry-run] [--yes] [--json]\n       drydock app remove <server> <app> [--purge] [--dry-run] [--yes] [--json]";

const OPTIONS: Spec = Spec {
    flags: &["dry-run", "yes", "json", "purge"],
    valued: &["port", "private", "public"],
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
    let action = match command.as_str() {
        "add" if !purge => Action::AddApp {
            server,
            app,
            port: option("port")
                .map(|port| {
                    let number = port
                        .parse::<u32>()
                        .map_err(|_| Error::usage("--port must be a number"))?;
                    Port::try_from(number).map_err(Error::usage)
                })
                .transpose()?,
            private: option("private")
                .map(|name| ServiceName::try_from(name.clone()).map_err(Error::usage))
                .transpose()?,
            public: option("public")
                .map(|host| Hostname::try_from(host.clone()).map_err(Error::usage))
                .transpose()?,
        },
        "remove"
            if ["port", "private", "public"]
                .iter()
                .all(|name| option(name).is_none()) =>
        {
            Action::RemoveApp { server, app, purge }
        }
        _ => return Err(Error::usage(USAGE)),
    };
    Ok(Request {
        action,
        dry_run: parsed.flags.contains("dry-run"),
        yes: parsed.flags.contains("yes"),
        json: parsed.flags.contains("json"),
    })
}
