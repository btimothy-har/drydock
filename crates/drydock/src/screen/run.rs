//! The terminal around `Screen`: raw mode, the event loop and the unlock, creation and engine
//! (plan and run) workers. It carries no rule of its own; what a key does is `Screen`'s.

use std::io::{self, IsTerminal};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

use crossterm::cursor::Show;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use drydock_core::error::{Error, Result};
use drydock_core::process::{Cancel, Runner, Secret};
use ratatui::DefaultTerminal;
use signal_hook::consts::SIGINT;
use signal_hook::flag;

use crate::cloudflare::Zones;
use crate::commands::server::Order;
use crate::engine::plan::Plan;
use crate::engine::{Engine, Mac, ThisMac, read_mac};
use crate::op::{Item, OpClient, sign_in};
use crate::operator::{FirstStart, read_item};
use crate::store::{OnePasswordStore, Store};
use crate::toolchain_pin::MainPin;
use crate::workdir::Workdir;

use super::{
    AppRead, Door, HeldItem, Home, Msg, Screen, ServerLogin, SignInRequest, Step, Wanted, Workers,
    check_server_action, choose_environment_action, create_worker, engine_worker, keep_action,
    keep_token_action, list_action, list_first_action, open_link_action, plan_action, plan_server,
    read_app_action, read_cloudflare_action, read_server_action, run_action, run_server,
    unlock_action,
};

const TICK: Duration = Duration::from_millis(100);

// Puts the terminal back however `run` ends.
struct Restore;

impl Drop for Restore {
    fn drop(&mut self) {
        ratatui::restore();
    }
}

fn terminal_failed(error: io::Error) -> Error {
    Error::failure(format!("the terminal failed: {error}"))
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

// `OpClient` is not `Send`, so every worker makes its own, as many as it needs, and a quit stops
// those that carry `cancel`. Each signs in through `door`, never on the terminal itself.
fn client(door: &Door, cancel: Option<&Cancel>) -> OpClient {
    let op = OpClient::from_environment().with_sign_in(door.sign_in());
    match cancel {
        Some(cancel) => op.with_cancel(cancel),
        None => op,
    }
}

// The item it reads is kept for the engine: the screen reads the operator item once.
fn start_unlock(workers: &mut Workers, tx: Sender<Msg>, held: HeldItem) {
    let door = workers.door();
    workers.spawn(move |cancel| {
        let op = client(&door, Some(&cancel));
        let store = OnePasswordStore::new(client(&door, Some(&cancel)));
        let home = home_dir();
        unlock_action(&op, &store, &held, home.as_deref(), &mut |msg| {
            let _ = tx.send(msg);
        });
    });
}

// What a plan and a run need: the engine, and the store and the vault Home is read from again. A
// plan runs on a runner that a quit cancels; a run is never cut halfway, and the screen does not
// quit until it is over. Its public addresses share what Cloudflare said lately in `zones`,
// and a plan and its run share one read of main's pin in `main_pin`.
fn with_engine(
    door: &Door,
    cancel: &Cancel,
    zones: &Zones,
    main_pin: &MainPin,
    cut_by_quit: bool,
    item: &Item,
    work: impl FnOnce(&Engine, &dyn Store, &str),
) -> Result<()> {
    let cancelled = cut_by_quit.then_some(cancel);
    let op = client(door, cancelled);
    let store = OnePasswordStore::new(client(door, cancelled));
    let runner = match cancelled {
        Some(cancel) => Runner::mac().with_cancel(cancel),
        None => Runner::mac(),
    };
    let workdir = Workdir::from_environment()?;
    let engine = Engine::new(&runner, &store, &workdir, item)
        .with_op(&op)
        .with_zones(zones.clone())
        .with_main_pin(main_pin.clone());
    work(&engine, &store, op.vault());
    Ok(())
}

// After a first start the item was just made and is not in memory: the first plan reads it.
fn start_plan<A: Order + Send + 'static>(
    workers: &mut Workers,
    tx: Sender<Msg>,
    held: HeldItem,
    action: A,
) {
    let zones = workers.zones();
    let main_pin = workers.plan_main_pin();
    let door = workers.door();
    workers.spawn(move |cancel| {
        let op = client(&door, Some(&cancel));
        let mut send = |msg| {
            let _ = tx.send(msg);
        };
        plan_server(&held, &op, &mut send, |item, send| {
            with_engine(
                &door,
                &cancel,
                &zones,
                &main_pin,
                true,
                item,
                |engine, _, _| {
                    plan_action(engine, &action, send);
                },
            )
        });
    });
}

// What an app's page asks for besides plans and runs. A quit stops it: whatever it had written by
// then, the same key on the page goes on from.
fn start_on_app(
    workers: &mut Workers,
    tx: Sender<Msg>,
    held: HeldItem,
    refused: fn(Error) -> Msg,
    work: impl FnOnce(&Engine, &mut dyn FnMut(Msg)) + Send + 'static,
) {
    let zones = workers.zones();
    let main_pin = workers.plan_main_pin();
    let door = workers.door();
    workers.spawn(move |cancel| {
        let op = client(&door, Some(&cancel));
        let mut send = |msg| {
            let _ = tx.send(msg);
        };
        engine_worker(&held, &op, refused, &mut send, |item, send| {
            with_engine(
                &door,
                &cancel,
                &zones,
                &main_pin,
                true,
                item,
                |engine, _, _| {
                    work(engine, send);
                },
            )
        });
    });
}

// A quit stops it.
fn start_read_app(workers: &mut Workers, tx: Sender<Msg>, held: HeldItem, read: AppRead) {
    let door = workers.door();
    workers.spawn(move |cancel| {
        let runner = Runner::mac().with_cancel(&cancel);
        let op = client(&door, Some(&cancel));
        let item = || held.get(|| read_item(&op));
        read_app_action(&runner, &op, item, &read, &mut |msg| {
            let _ = tx.send(msg);
        });
    });
}

// The run reads `stop` between its steps; a quit does not cut it.
fn start_run<A: Order + Send + 'static>(
    workers: &mut Workers,
    tx: Sender<Msg>,
    held: HeldItem,
    (action, plan): (A, Plan),
    stop: Arc<AtomicBool>,
) {
    let zones = workers.zones();
    let main_pin = workers.main_pin();
    let door = workers.door();
    workers.spawn(move |cancel| {
        let op = client(&door, Some(&cancel));
        let mut send = |msg| {
            let _ = tx.send(msg);
        };
        run_server(&held, &op, &mut send, |item, send| {
            with_engine(
                &door,
                &cancel,
                &zones,
                &main_pin,
                false,
                item,
                |engine, store, vault| {
                    let stopped = || stop.load(Ordering::Relaxed);
                    run_action(engine, store, vault, &action, &plan, &stopped, send);
                },
            )
        });
    });
}

// This Mac as Local shows it: the lists, the marker and git, read off the screen's thread, since
// git takes its time. No 1Password and no network call.
fn read_this_mac(runner: &Runner) -> Result<ThisMac> {
    let mac = Mac::from_environment(|name| std::env::var_os(name))?;
    read_mac(runner, &Workdir::from_environment()?, mac)
}

// A quit stops it.
fn start_read_mac(workers: &mut Workers, tx: Sender<Msg>) {
    workers.spawn(move |cancel| {
        let _ = tx.send(Msg::MacRead(read_this_mac(
            &Runner::mac().with_cancel(&cancel),
        )));
    });
}

// This Mac's engine, as `drydock toolchain --local` has it: no operator item, and a store it
// never calls, so Local plans and runs whatever came of Cloud's unlock. A plan and its run share
// one read of main's pin in `main_pin`.
fn with_mac_engine<T>(
    runner: &Runner,
    main_pin: &MainPin,
    work: impl FnOnce(&Engine) -> Result<T>,
) -> Result<T> {
    let store = OnePasswordStore::new(OpClient::from_environment());
    let workdir = Workdir::from_environment()?;
    let item = Item::default();
    work(&Engine::new(runner, &store, &workdir, &item).with_main_pin(main_pin.clone()))
}

// A quit stops it.
fn start_plan_mac(workers: &mut Workers, tx: Sender<Msg>, mac: Mac) {
    let main_pin = workers.plan_main_pin();
    workers.spawn(move |cancel| {
        let runner = Runner::mac().with_cancel(&cancel);
        let planned = with_mac_engine(&runner, &main_pin, |engine| engine.plan_mac(&mac));
        let _ = tx.send(Msg::MacPlanned(planned));
    });
}

// The run reads `stop` between its steps; a quit does not cut it. This Mac is read again after.
fn start_run_mac(
    workers: &mut Workers,
    tx: Sender<Msg>,
    (mac, plan): (Mac, Plan),
    stop: Arc<AtomicBool>,
) {
    let main_pin = workers.main_pin();
    workers.spawn(move |_| {
        let runner = Runner::mac();
        let stopped = || stop.load(Ordering::Relaxed);
        let mut emit = |event| {
            let _ = tx.send(Msg::Progress(event));
        };
        let ran = with_mac_engine(&runner, &main_pin, |engine| {
            engine.run_mac(&mac, &plan, &mut emit, &stopped)
        })
        .and_then(|_| read_this_mac(&runner));
        let _ = tx.send(Msg::MacRan(ran));
    });
}

// The checks, the settings and the operator item are made off the screen's thread: curl and
// 1Password take their time, and 1Password may ask for approval. A quit stops it, and a stop at
// any point leaves a vault the first start can repeat. A failed check is only reported: the
// screen returns to the form on hearing it.
fn start_create(workers: &mut Workers, tx: Sender<Msg>, first: FirstStart) {
    let door = workers.door();
    workers.spawn(move |cancel| {
        let runner = Runner::mac().with_cancel(&cancel);
        let op = client(&door, Some(&cancel));
        let store = OnePasswordStore::new(client(&door, Some(&cancel)));
        let home = home_dir();
        create_worker(&runner, &op, &store, &first, home.as_deref(), &mut |msg| {
            let _ = tx.send(msg);
        });
    });
}

// The read of a pick list is made off the screen's thread, as the checks are: curl takes its time.
// A quit stops it.
fn start_list(workers: &mut Workers, tx: Sender<Msg>, held: HeldItem, wanted: Wanted) {
    let door = workers.door();
    workers.spawn(move |cancel| {
        let listed = held
            .get(|| read_item(&client(&door, Some(&cancel))))
            .and_then(|item| list_action(&Runner::mac().with_cancel(&cancel), &item, &wanted));
        let _ = tx.send(Msg::Listed(wanted, listed));
    });
}

// As `start_list`, before there is an operator item: 1Password is not asked.
fn start_first_list(workers: &mut Workers, tx: Sender<Msg>, wanted: Wanted, key: Secret) {
    workers.spawn(move |cancel| {
        let listed = list_first_action(&Runner::mac().with_cancel(&cancel), &key);
        let _ = tx.send(Msg::Listed(wanted, listed));
    });
}

// The read of a server's toolchain is made off the screen's thread: the login and ssh take their
// time. A quit stops it.
fn start_read_server(workers: &mut Workers, tx: Sender<Msg>, held: HeldItem, login: ServerLogin) {
    let door = workers.door();
    workers.spawn(move |cancel| {
        let msg = match held.get(|| read_item(&client(&door, Some(&cancel)))) {
            Ok(item) => read_server_action(&Runner::mac().with_cancel(&cancel), &item, &login),
            Err(error) => Msg::ServerRead(login.read, Err(error)),
        };
        let _ = tx.send(msg);
    });
}

// The check of a server is made off the screen's thread, as its read is: the login and ssh take
// their time. A quit stops it. Any failure, the operator item's too, is an offline server.
fn start_check_server(workers: &mut Workers, tx: Sender<Msg>, held: HeldItem, login: ServerLogin) {
    let door = workers.door();
    workers.spawn(move |cancel| {
        let msg = match held.get(|| read_item(&client(&door, Some(&cancel)))) {
            Ok(item) => check_server_action(&Runner::mac().with_cancel(&cancel), &item, &login),
            Err(error) => Msg::ServerChecked(login.read, login.server, Err(error)),
        };
        let _ = tx.send(msg);
    });
}

// The credential is checked and kept off the screen's thread, as the first start is: curl and
// 1Password take their time. A quit stops it.
fn start_cloudflare(workers: &mut Workers, tx: Sender<Msg>, token: Secret) {
    let zones = workers.zones();
    let door = workers.door();
    workers.spawn(move |cancel| {
        let runner = Runner::mac().with_cancel(&cancel);
        let op = client(&door, Some(&cancel));
        keep_action(&runner, &op, &zones, token, &mut |msg| {
            let _ = tx.send(msg);
        });
    });
}

// What the token sees is asked of Cloudflare off the screen's thread, as the other reads are: the
// item comes from 1Password and the domains from curl, which take their time. A quit stops it.
fn start_read_cloudflare(workers: &mut Workers, tx: Sender<Msg>, fresh: bool) {
    let zones = workers.zones();
    let door = workers.door();
    workers.spawn(move |cancel| {
        let runner = Runner::mac().with_cancel(&cancel);
        let op = client(&door, Some(&cancel));
        read_cloudflare_action(&runner, &op, &zones, fresh, &mut |msg| {
            let _ = tx.send(msg);
        });
    });
}

// `op signin` with the terminal as a command has it: the screen is left, and come back to with
// what was typed meanwhile thrown away, so no key meant for `op` is taken for one of the
// screen's. After a failure the screen stays away until Enter, so that what `op` said can be
// read; the worker has its answer before that, and a run goes on or ends without the wait.
fn sign_in_on_the_terminal(terminal: &mut DefaultTerminal, request: SignInRequest) -> Result<()> {
    disable_raw_mode().map_err(terminal_failed)?;
    execute!(io::stdout(), LeaveAlternateScreen, Show).map_err(terminal_failed)?;
    eprintln!("drydock: signing in to 1Password: approve it in the 1Password app, or answer here");
    let signed_in = sign_in::attended(&Runner::mac());
    let failed = signed_in.is_err();
    request.answer(signed_in);
    enable_raw_mode().map_err(terminal_failed)?;
    while event::poll(Duration::ZERO).map_err(terminal_failed)? {
        event::read().map_err(terminal_failed)?;
    }
    if failed {
        eprint!("drydock: op signin failed; press Enter to go back\r\n");
        while !goes_back(&event::read().map_err(terminal_failed)?) {}
    }
    execute!(io::stdout(), EnterAlternateScreen).map_err(terminal_failed)?;
    terminal.clear().map_err(terminal_failed)
}

// Enter, or Ctrl-C, which raw mode gives as a key: it ends the wait and not drydock.
fn goes_back(event: &Event) -> bool {
    matches!(event, Event::Key(key) if key.kind == KeyEventKind::Press
        && (key.code == KeyCode::Enter
            || key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL)))
}

/// Runs the screen until the owner quits.
pub fn run() -> Result<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(Error::failure("the screen needs a terminal"));
    }
    // Made first: `try_init` may fail after it has turned raw mode on.
    let _restore = Restore;
    let mut terminal = ratatui::try_init().map_err(terminal_failed)?;
    // Dropped before the terminal is restored: leaving the screen kills what the workers run and
    // waits for them.
    let mut workers = Workers::new();
    // Declared after the workers, so dropped before them: a worker that waits for a sign-in is
    // refused, not waited for forever.
    let sign_ins = workers.sign_ins();
    // Ctrl-C ends drydock as ever, but while `op signin` has the terminal it ends only that.
    let interruptible = Arc::new(AtomicBool::new(true));
    flag::register_conditional_default(SIGINT, interruptible.clone())
        .map_err(|e| Error::failure(format!("cannot watch for Ctrl-C: {e}")))?;
    let (tx, rx) = mpsc::channel();
    let held = HeldItem::default();
    // Set by a stop at the person's word; the run in progress reads it between its steps.
    let mut stop = Arc::new(AtomicBool::new(false));
    start_unlock(&mut workers, tx.clone(), held.clone());
    let home = Home {
        vault: OpClient::from_environment().vault().to_owned(),
        ..Home::default()
    };
    let mut screen = Screen::new(home);
    let mut last = Instant::now();
    loop {
        // The run page counts the seconds of the step it is on.
        screen.on(Msg::Tick(last.elapsed()));
        last = Instant::now();
        while let Ok(msg) = rx.try_recv() {
            screen.on(msg);
        }
        for login in screen.take_checks() {
            start_check_server(&mut workers, tx.clone(), held.clone(), login);
        }
        if let Some(read) = screen.take_app_read() {
            start_read_app(&mut workers, tx.clone(), held.clone(), read);
        }
        if let Some(requests) = &sign_ins {
            while let Ok(request) = requests.try_recv() {
                interruptible.store(false, Ordering::SeqCst);
                let back = sign_in_on_the_terminal(&mut terminal, request);
                interruptible.store(true, Ordering::SeqCst);
                back?;
            }
        }
        terminal
            .draw(|frame| screen.draw(frame))
            .map_err(terminal_failed)?;
        if !event::poll(TICK).map_err(terminal_failed)? {
            continue;
        }
        if let Event::Key(key) = event::read().map_err(terminal_failed)?
            && key.kind == KeyEventKind::Press
        {
            match screen.key(key) {
                Step::Stay => {}
                Step::Retry => start_unlock(&mut workers, tx.clone(), held.clone()),
                Step::Quit => {
                    // What a quit leaves running is waited for after this: say so on the plain
                    // terminal, not on the screen's.
                    if let Some(what) = screen.working() {
                        ratatui::restore();
                        eprintln!("drydock is stopping {what} …");
                    }
                    return Ok(());
                }
                Step::Create(first) => start_create(&mut workers, tx.clone(), first),
                Step::PlanServer(action) => {
                    start_plan(&mut workers, tx.clone(), held.clone(), action)
                }
                Step::PlanVolume(action) => {
                    start_plan(&mut workers, tx.clone(), held.clone(), action)
                }
                Step::Run(action, plan) => {
                    stop = Arc::new(AtomicBool::new(false));
                    start_run(
                        &mut workers,
                        tx.clone(),
                        held.clone(),
                        (action, plan),
                        stop.clone(),
                    );
                }
                Step::RunVolume(action, plan) => {
                    stop = Arc::new(AtomicBool::new(false));
                    start_run(
                        &mut workers,
                        tx.clone(),
                        held.clone(),
                        (action, plan),
                        stop.clone(),
                    );
                }
                Step::Stop => stop.store(true, Ordering::Relaxed),
                Step::List(wanted) => start_list(&mut workers, tx.clone(), held.clone(), wanted),
                Step::ListFirst { wanted, key } => {
                    start_first_list(&mut workers, tx.clone(), wanted, key)
                }
                Step::KeepCloudflare(token) => start_cloudflare(&mut workers, tx.clone(), token),
                Step::ReadCloudflare { fresh } => {
                    start_read_cloudflare(&mut workers, tx.clone(), fresh)
                }
                Step::ReadMac => start_read_mac(&mut workers, tx.clone()),
                Step::PlanMac(mac) => start_plan_mac(&mut workers, tx.clone(), mac),
                Step::RunMac(mac, plan) => {
                    stop = Arc::new(AtomicBool::new(false));
                    start_run_mac(&mut workers, tx.clone(), (mac, plan), stop.clone());
                }
                Step::ReadServer(login) => {
                    start_read_server(&mut workers, tx.clone(), held.clone(), login)
                }
                Step::ChooseEnvironment {
                    server,
                    app,
                    choice,
                } => start_on_app(
                    &mut workers,
                    tx.clone(),
                    held.clone(),
                    |error| Msg::EnvironmentChosen(Err(error)),
                    move |engine, send| {
                        choose_environment_action(engine, &server, &app, &choice, send);
                    },
                ),
                Step::KeepToken { server, app, token } => start_on_app(
                    &mut workers,
                    tx.clone(),
                    held.clone(),
                    |error| Msg::TokenKept(Err(error)),
                    move |engine, send| keep_token_action(engine, &server, &app, token, send),
                ),
                Step::OpenLink => {
                    let tx = tx.clone();
                    workers.spawn(move |cancel| {
                        let _ = tx.send(open_link_action(&Runner::mac().with_cancel(&cancel)));
                    });
                }
            }
        }
    }
}
