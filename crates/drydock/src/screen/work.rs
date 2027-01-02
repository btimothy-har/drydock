//! The bodies of the workers that drive the engine, apart from the threads and the terminal
//! that run them, so a test calls them as the terminal does.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use drydock_core::error::{Error, Result};
use drydock_core::process::{Cmd, Program, Runner, Secret};
use drydock_core::types::{AppName, ServerName};

use crate::agent_file;
use crate::cloudflare::{Outcome, Zones, keep};
use crate::commands::server::Order;
use crate::engine::Engine;
use crate::engine::plan::Plan;
use crate::engine::{Action, EnvironmentChoice, Installed, local_time};
use crate::op::{Item, OpClient};
use crate::operator::{FirstStart, first_start, read_item};
use crate::remote::Remote;
use crate::ssh::Login;
use crate::store::Store;
use crate::toolchain_pin::date;
use crate::vendor::{Listed, Network, Vendors, network_in};

use super::{
    AppRead, Cloudflare, HeldItem, Home, Msg, SERVICE_ACCOUNT_LINK, ServerAnswer, ServerLogin,
    Toolchain, Wanted, read_home,
};

// How long the read's login holds the admin key: a call or two.
const READ_WINDOW: Duration = Duration::from_secs(60);

/// Reads what `login`'s server says of itself as a machine and its toolchain over its admin login,
/// and says when that was installed in this Mac's time: exactly one `Msg::ServerRead`.
pub fn read_server_action(runner: &Runner, item: &Item, login: &ServerLogin) -> Msg {
    let read = admin_login(runner, item, login).and_then(|admin| {
        Ok(ServerAnswer {
            toolchain: toolchain_of(runner, &admin)?,
            system: Remote::new(&admin).system_status()?,
        })
    });
    Msg::ServerRead(login.read, read)
}

/// The read of the toolchain alone, as the check of the server's row: exactly one
/// `Msg::ServerChecked`. The server is online when the login and the read worked.
pub fn check_server_action(runner: &Runner, item: &Item, login: &ServerLogin) -> Msg {
    Msg::ServerChecked(
        login.read,
        login.server.clone(),
        admin_login(runner, item, login).and_then(|admin| toolchain_of(runner, &admin)),
    )
}

fn admin_login<'a>(runner: &'a Runner, item: &Item, login: &ServerLogin) -> Result<Login<'a>> {
    let key = item.field("admin key")?;
    let host_key = login.host_key.as_ref();
    Login::start(runner, key, &login.host, host_key, READ_WINDOW)
}

fn toolchain_of(runner: &Runner, admin: &Login) -> Result<Toolchain> {
    let found = Remote::new(admin).read_toolchain()?;
    Ok(Toolchain {
        installed: found.switched.map(|switched| Installed {
            at: local_time(runner, switched.at.to_string()),
            nixpkgs_date: switched.lock.as_deref().and_then(date),
        }),
        lists: found.lists,
    })
}

/// The rows of `wanted`, read from Vultr with the operator item's key.
pub fn list_action(runner: &Runner, item: &Item, wanted: &Wanted) -> Result<Vec<Listed>> {
    let key = item.field("vultr api key")?;
    let vendors = Vendors::new(runner);
    match wanted {
        Wanted::Regions { network } => {
            let mut regions = vendors.vultr_regions(key)?;
            // With no word of the networks the list is read all the same: the plan says it.
            if let (Some(network), Ok(networks)) = (network, vendors.vultr_networks(key)) {
                for region in &mut regions {
                    if let Network::Missing(why) = network_in(&networks, network, &region.id) {
                        region.warning = Some(why);
                    }
                }
            }
            Ok(regions)
        }
        Wanted::FirstRegions { .. } => vendors.vultr_regions(key),
        Wanted::Sizes { region } => vendors.vultr_sizes(key, region),
    }
}

/// Vultr's regions, read with the key typed at the first start.
pub fn list_first_action(runner: &Runner, key: &Secret) -> Result<Vec<Listed>> {
    Vendors::new(runner).vultr_regions(key)
}

/// Reads what an app's page waits for: the person's Environments, sent first, since a server that
/// does not answer takes its time, then the names of the secrets when there is a login. `item` is
/// asked for only then.
pub fn read_app_action(
    runner: &Runner,
    op: &OpClient,
    item: impl FnOnce() -> Result<Arc<Item>>,
    read: &AppRead,
    send: &mut dyn FnMut(Msg),
) {
    send(Msg::Environments(read.read, op.environments()));
    if let Some(login) = &read.login {
        let names = item().and_then(|item| {
            Remote::new(&admin_login(runner, &item, login)?).secret_names(&read.app)
        });
        send(Msg::SecretNames(read.read, names));
    }
}

/// Gives the app its Environment: exactly one `Msg::EnvironmentChosen`.
pub fn choose_environment_action(
    engine: &Engine,
    server: &ServerName,
    app: &AppName,
    choice: &EnvironmentChoice,
    send: &mut dyn FnMut(Msg),
) {
    send(Msg::EnvironmentChosen(
        engine.choose_environment(server, app, choice),
    ));
}

/// Keeps the token given for the app: exactly one `Msg::TokenKept`, and when it is kept, the plan
/// that has the server load the secrets with it.
pub fn keep_token_action(
    engine: &Engine,
    server: &ServerName,
    app: &AppName,
    token: Secret,
    send: &mut dyn FnMut(Msg),
) {
    let kept = engine.keep_token(server, app, token);
    let plan = kept.is_ok();
    send(Msg::TokenKept(kept));
    if plan {
        let action = Action::Secrets {
            server: server.clone(),
            app: app.clone(),
        };
        plan_action(engine, &action, send);
    }
}

/// Opens the page of 1password.com that makes a service account in the browser.
pub fn open_link_action(runner: &Runner) -> Msg {
    let opened = runner
        .run(Cmd::new(Program::Open).arg(SERVICE_ACCOUNT_LINK))
        .and_then(|out| match out.status {
            0 => Ok(()),
            _ => Err(Error::failure("open refused the address")),
        });
    Msg::LinkOpened(opened)
}

/// Asks the engine for the plan of a server's or a volume's action and sends the answer: exactly
/// one message.
pub fn plan_action(engine: &Engine, action: &dyn Order, send: &mut dyn FnMut(Msg)) {
    send(Msg::Planned(action.plan(engine)));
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

/// The worker of anything the engine does: the operator item is the one `held` keeps, or read once
/// with `op`. `then` makes the engine from
/// it and does the work; when either fails, `refused` is the one message that answers.
pub fn engine_worker(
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
    engine_worker(held, op, |error| Msg::Planned(Err(error)), send, then);
}

/// The worker of a run: `then` runs with the item, or the run page hears of the refusal.
pub fn run_server(
    held: &HeldItem,
    op: &OpClient,
    send: &mut dyn FnMut(Msg),
    then: impl FnOnce(&Item, &mut dyn FnMut(Msg)) -> Result<()>,
) {
    engine_worker(held, op, |error| Msg::Ran(Err(error)), send, then);
}
