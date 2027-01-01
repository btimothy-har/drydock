//! `drydock app add`, `address`, `remove` and `secrets`: the words they take. The plan, the
//! question and the run are `server::drive`'s, as for `drydock server new`.

use std::collections::BTreeMap;

use drydock_core::cli::parse as read;
use drydock_core::error::{Error, Result};
use drydock_core::types::{
    AppName, Hostname, Port, ServerName, ServiceLabel, ServiceName, name_of_service,
};

use super::describe::Known;
use super::help::usage;
use super::server::Request;
use crate::engine::{Action, At, ServiceAt};

/// A command line that is accepted: nothing has been read or touched to accept it.
pub fn parse(args: &[String]) -> Result<Request> {
    let known = Known::of("app");
    let parsed = read(&known.spec(), args.iter().cloned())?;
    let [command, server, app] = parsed.positionals.as_slice() else {
        return Err(usage("app", args));
    };
    let server = ServerName::try_from(server.clone()).map_err(Error::usage)?;
    let app = AppName::try_from(app.clone()).map_err(Error::usage)?;
    let option = |name: &str| parsed.values.get(name);
    let purge = parsed.flags.contains("purge");
    let names_no_address = !parsed.flags.contains("private")
        && ["port", "public"].iter().all(|name| option(name).is_none());
    let private = parsed.flags.contains("private");
    let service = option("service")
        .map(|service| ServiceLabel::try_from(service.clone()).map_err(Error::usage))
        .transpose()?;
    let name = match &service {
        None => app.to_string(),
        Some(service) => name_of_service(&app, service)
            .map_err(Error::usage)?
            .to_string(),
    };
    let public = option("public")
        .map(|domain| Hostname::try_from(format!("{name}.{domain}")).map_err(Error::usage))
        .transpose()?;
    let port = option("port")
        .map(|port| {
            let number =
                (port.parse::<u32>()).map_err(|_| Error::usage("--port must be a number"))?;
            Port::try_from(number).map_err(Error::usage)
        })
        .transpose()?;
    let remove = parsed.flags.contains("remove");
    if (service.is_some() || remove) && (command != "address" || purge) {
        return Err(usage("app", args));
    }
    if let Some(service) = (service.as_ref()).filter(|_| !remove && !private && public.is_none()) {
        return Err(Error::usage(format!(
            "service {service} needs an address: give --private, --public <domain> or both, or take the service away with --remove"
        )));
    }
    let action = match command.as_str() {
        "address" if remove => match service.filter(|_| names_no_address) {
            Some(service) => Action::SwitchApp {
                server,
                app,
                own: None,
                services: BTreeMap::from([(service, None)]),
            },
            None => return Err(usage("app", args)),
        },
        "address" if service.is_some() => {
            let at = At { private, public };
            let wanted = service.map(|service| (service, Some(ServiceAt { port, at })));
            Action::SwitchApp {
                server,
                app,
                own: None,
                services: wanted.into_iter().collect(),
            }
        }
        "add" if !purge => Action::AddApp {
            server,
            port,
            private: private
                .then(|| ServiceName::try_from(app.as_str().to_owned()).map_err(Error::usage))
                .transpose()?,
            public,
            app,
        },
        // The addresses it names are those the app then has: none is no address at all.
        "address" if !purge && port.is_none() && !names_no_address => Action::SwitchApp {
            server,
            app,
            own: Some(At { private, public }),
            services: BTreeMap::new(),
        },
        "remove" if names_no_address => Action::RemoveApp { server, app, purge },
        "secrets" if names_no_address && !purge => Action::Secrets { server, app },
        _ => return Err(usage("app", args)),
    };
    Ok(Request {
        action,
        dry_run: parsed.flags.contains("dry-run"),
        yes: parsed.flags.contains("yes"),
        json: parsed.flags.contains("json"),
    })
}
