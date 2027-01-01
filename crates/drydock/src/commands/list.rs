//! `drydock list`: the servers and their apps, each address on a row, or as one JSON document.
//! Read from 1Password's items alone: no state, no vendor and no server is asked.

use std::io::Write;

use drydock_core::cli::parse as read;
use drydock_core::error::{Error, Result};
use drydock_core::types::Port;
use serde::Serialize;

use super::describe::Known;
use super::help::usage;
use crate::model::Address;
use crate::store::{Snapshot, Store, Want};

// What `--json` prints. `docs/reference/list.md` lists the fields, which scripts go by: one may be
// added, and none renamed or removed.
#[derive(Serialize)]
struct Document {
    servers: Vec<Server>,
}

#[derive(Serialize)]
struct Server {
    name: String,
    finished: bool,
    apps: Vec<App>,
}

#[derive(Serialize)]
struct App {
    #[serde(flatten)]
    own: Place,
    services: Vec<Place>,
}

/// Where an app or a service answers.
#[derive(Serialize)]
struct Place {
    name: String,
    port: Port,
    private: Option<String>,
    public: Option<String>,
}

/// Whether `--json` is asked.
pub fn parse(args: &[String]) -> Result<bool> {
    let parsed = read(&Known::of("list").spec(), args.iter().cloned())?;
    if !parsed.positionals.is_empty() {
        return Err(usage("list", args));
    }
    Ok(parsed.flags.contains("json"))
}

pub fn list(store: &dyn Store, json: bool, out: &mut impl Write) -> Result<()> {
    let found = document(&store.load(&Want::default())?);
    let text = if json {
        serde_json::to_string_pretty(&found).expect("the list is JSON")
    } else {
        table(&found)
    };
    writeln!(out, "{text}").map_err(|e| Error::failure(format!("cannot write the output: {e}")))
}

fn document(snapshot: &Snapshot) -> Document {
    let tailnet = snapshot.settings.as_ref().map(|s| &s.tailnet);
    let app = |(name, app): (&_, &crate::model::App)| {
        let place = |address: Address| Place {
            name: address.name(name),
            port: address.port,
            private: (address.private.zip(tailnet)).map(|(host, net)| format!("{host}.{net}")),
            public: address.public.map(ToString::to_string),
        };
        let mut places = app.addresses().map(place);
        App {
            own: places.next().expect("an app's own address comes first"),
            services: places.collect(),
        }
    };
    let servers = (snapshot.servers.iter()).map(|(name, row)| Server {
        name: name.to_string(),
        finished: !row.record.making,
        apps: row.record.apps.iter().map(app).collect(),
    });
    Document {
        servers: servers.collect(),
    }
}

fn table(found: &Document) -> String {
    if found.servers.is_empty() {
        return "no servers".to_owned();
    }
    let mut rows = vec![["SERVER", "APP", "PORT", "PRIVATE", "PUBLIC"].map(str::to_owned)];
    for server in &found.servers {
        let name = match server.finished {
            true => server.name.clone(),
            false => format!("{} (not finished)", server.name),
        };
        let none = || "-".to_owned();
        if server.apps.is_empty() {
            rows.push([name.clone(), none(), none(), none(), none()]);
        }
        for place in
            (server.apps.iter()).flat_map(|app| [&app.own].into_iter().chain(&app.services))
        {
            rows.push([
                name.clone(),
                place.name.clone(),
                place.port.to_string(),
                place.private.clone().unwrap_or_else(none),
                place.public.clone().unwrap_or_else(none),
            ]);
        }
    }
    let width = |column: usize| rows.iter().map(|row| row[column].len()).max().unwrap_or(0);
    let widths = [0, 1, 2, 3].map(width);
    let line = |[server, app, port, private, public]: &[String; 5]| {
        let [a, b, c, d] = widths;
        format!("{server:<a$}  {app:<b$}  {port:<c$}  {private:<d$}  {public}")
    };
    rows.iter().map(line).collect::<Vec<_>>().join("\n")
}
