//! The bodies of the workers that drive the engine, apart from the threads and the terminal
//! that run them, so a test calls them as the terminal does.

use std::path::Path;
use std::time::Duration;

use drydock_core::error::{Error, Result};
use drydock_core::process::{Runner, Secret};

use crate::agent_file;
use crate::cloudflare::{Outcome, Zones, keep};
use crate::commands::server::Order;
use crate::engine::Engine;
use crate::engine::plan::Plan;
use crate::engine::{Installed, local_time};
use crate::op::{Item, OpClient};
use crate::operator::{FirstStart, first_start, read_item};
use crate::remote::Remote;
use crate::ssh::Login;
use crate::store::Store;
use crate::toolchain_pin::date;
use crate::vendor::{Listed, Vendors};

use super::{Cloudflare, HeldItem, Home, Msg, ServerLogin, Wanted, read_home};

// How long the read's login holds the admin key: one call.
const READ_WINDOW: Duration = Duration::from_secs(60);

/// Reads the toolchain of `login`'s server over its admin login, and says when it was installed
/// in this Mac's time: exactly one `Msg::ServerRead`.
pub fn read_server_action(runner: &Runner, item: &Item, login: &ServerLogin) -> Msg {
    let read = item
        .field("admin key")
        .and_then(|key| {
            let admin = Login::start(
                runner,
                key,
                &login.host,
                login.host_key.as_ref(),
                READ_WINDOW,
            )?;
            Remote::new(&admin).toolchain_installed()
        })
        .map(|found| {
            found.map(|switched| Installed {
                at: local_time(runner, switched.at.to_string()),
                nixpkgs_date: switched.lock.as_deref().and_then(date),
            })
        });
    Msg::ServerRead(login.read, read)
}

/// Whether `login`'s server answers the admin login, with the host key on record: exactly one
/// `Msg::ServerChecked`, and one ssh call.
pub fn check_server_action(runner: &Runner, item: &Item, login: &ServerLogin) -> Msg {
    let online = item
        .field("admin key")
        .and_then(|key| {
            Login::start(
                runner,
                key,
                &login.host,
                login.host_key.as_ref(),
                READ_WINDOW,
            )
        })
        .is_ok_and(|admin| Remote::new(&admin).answers());
    Msg::ServerChecked(login.read, login.server.clone(), online)
}

/// The rows of `wanted`, read from Vultr with the operator item's key.
pub fn list_action(runner: &Runner, item: &Item, wanted: &Wanted) -> Result<Vec<Listed>> {
    let key = item.field("vultr api key")?;
    let vendors = Vendors::new(runner);
    match wanted {
        Wanted::Regions => vendors.vultr_regions(key),
        Wanted::Sizes { region } => vendors.vultr_sizes(key, region),
    }
}

/// Asks the engine for the plan of a server's or a volume's action and sends the answer: exactly
/// one message.
pub fn plan_action(engine: &Engine, action: &dyn Order, send: &mut dyn FnMut(Msg)) {
    send(Msg::ServerPlanned(action.plan(engine)));
}

/// Runs `plan`, sending each event as it happens, then the Home read again from `store`, or the
/// error that ended the run: `Msg::Ran` is sent once, last.
pub fn run_action(
    engine: &Engine,
    store: &dyn Store,
    vault: &str,
    action: &dyn Order,
    plan: &Plan,
    stop: &dyn Fn() -> bool,
    send: &mut dyn FnMut(Msg),
) {
    let ran = action
        .run(engine, plan, &mut |event| send(Msg::Progress(event)), stop)
        .and_then(|_| Home::read(store, vault));
    send(Msg::Ran(ran));
}

/// The first start's checks, then the settings and the operator item: every `Checked` is sent
/// before at most one `Created`, and a failed check sends only `Checked`.
pub fn create_action(
    runner: &Runner,
    op: &OpClient,
    store: &dyn Store,
    first: &FirstStart,
    send: &mut dyn FnMut(Msg),
) {
    let started = first_start(runner, op, store, first, |lines| {
        send(Msg::Checked(lines.to_vec()));
    });
    match started {
        Ok(None) => {}
        Ok(Some(())) => send(Msg::Created(Home::read(store, op.vault()))),
        Err(error) => send(Msg::Created(Err(error))),
    }
}

/// Checks the Cloudflare credential and keeps it: the check's line when `keep` tells one, then
/// exactly one `Msg::CloudflareKept`, which is the end of the submission. A token newly kept
/// makes what `zones` holds of the one before stale, so it is dropped.
pub fn keep_action(
    runner: &Runner,
    op: &OpClient,
    zones: &Zones,
    token: Secret,
    send: &mut dyn FnMut(Msg),
) {
    let kept = keep(runner, op, token, |check| {
        send(Msg::CloudflareChecked(check.clone()));
    });
    if matches!(kept, Ok(Outcome::Made)) {
        zones.forget();
    }
    send(Msg::CloudflareKept(kept));
}

/// Asks Cloudflare what the token of the item sees, `fresh` of Cloudflare itself and else of what
/// it said lately in `zones`: exactly one `Msg::CloudflareRead`, which says which it was.
pub fn read_cloudflare_action(
    runner: &Runner,
    op: &OpClient,
    zones: &Zones,
    fresh: bool,
    send: &mut dyn FnMut(Msg),
) {
    send(Msg::CloudflareRead {
        fresh,
        answer: Cloudflare::read(runner, op, zones, fresh),
    });
}

/// What a first start adds to `create_action`: once the Home is made, the offer of the agent file
/// for the vault in use.
pub fn create_worker(
    runner: &Runner,
    op: &OpClient,
    store: &dyn Store,
    first: &FirstStart,
    home: Option<&Path>,
    send: &mut dyn FnMut(Msg),
) {
    let mut made = false;
    create_action(runner, op, store, first, &mut |msg| {
        made |= matches!(msg, Msg::Created(Ok(_)));
        send(msg);
    });
    if made {
        offer_agent_file(home, op.vault(), send);
    }
}

/// Reads Home, telling `send` what it waits for, and keeps the operator item it read in `held`
/// for the plans after it. `Msg::Unlocked` is sent once; the agent file is offered after a Home.
pub fn unlock_action(
    op: &OpClient,
    store: &dyn Store,
    held: &HeldItem,
    home: Option<&Path>,
    send: &mut dyn FnMut(Msg),
) {
    let result = read_home(op, store, |left| send(Msg::Waiting(left))).map(|read| {
        read.map(|(found, item)| {
            held.keep(item);
            found
        })
    });
    let unlocked = matches!(result, Ok(Some(_)));
    send(Msg::Unlocked(result));
    if unlocked {
        offer_agent_file(home, op.vault(), send);
    }
}

// What the agent file needs is read after the Home is sent: the page that offers the change comes
// after the unlock, once. Where there is no home folder there is nothing to offer.
fn offer_agent_file(home: Option<&Path>, vault: &str, send: &mut dyn FnMut(Msg)) {
    if let Some(home) = home {
        send(Msg::AgentFile(agent_file::pending(home, vault)));
    }
}

// The operator item is the one `held` keeps, or read once with `op`. `then` makes the engine from
// it and does the work; when either fails, `refused` is the one message that answers.
fn server_worker(
    held: &HeldItem,
    op: &OpClient,
    refused: fn(Error) -> Msg,
    send: &mut dyn FnMut(Msg),
    then: impl FnOnce(&Item, &mut dyn FnMut(Msg)) -> Result<()>,
) {
    let driven = held
        .get(|| read_item(op))
        .and_then(|item| then(&item, send));
    if let Err(error) = driven {
        send(refused(error));
    }
}

/// The worker of a plan: `then` plans with the item, or the plan page hears of the refusal.
pub fn plan_server(
    held: &HeldItem,
    op: &OpClient,
    send: &mut dyn FnMut(Msg),
    then: impl FnOnce(&Item, &mut dyn FnMut(Msg)) -> Result<()>,
) {
    server_worker(held, op, |error| Msg::ServerPlanned(Err(error)), send, then);
}

/// The worker of a run: `then` runs with the item, or the run page hears of the refusal.
pub fn run_server(
    held: &HeldItem,
    op: &OpClient,
    send: &mut dyn FnMut(Msg),
    then: impl FnOnce(&Item, &mut dyn FnMut(Msg)) -> Result<()>,
) {
    server_worker(held, op, |error| Msg::Ran(Err(error)), send, then);
}
