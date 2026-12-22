//! Which plain command a command line asks for, and what a command that changes something needs
//! from this machine.

pub mod app;
pub mod ask;
pub mod interrupt;
pub mod server;
pub mod toolchain;
pub mod volume;

use std::fmt::Display;
use std::io::{IsTerminal, Write};

use drydock_core::error::{Error, Result};
use drydock_core::process::{Cancel, Runner};

use crate::engine::Engine;
use crate::op::{Item, OpClient};
use crate::operator;
use crate::remote::plain;
use crate::store::OnePasswordStore;
use crate::workdir::Workdir;

pub struct Command {
    pub name: &'static str,
    pub run: fn(&[String]) -> Result<()>,
}

/// Writes a line to standard error. A standard error that cannot be written to loses the line:
/// `eprintln!` would panic, and a panic in the signal thread must not end a run.
pub fn say(line: impl Display) {
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// The plain commands, by the word that names them.
pub const COMMANDS: &[Command] = &[
    Command {
        name: "server",
        run: server_command,
    },
    Command {
        name: "app",
        run: app_command,
    },
    Command {
        name: "storage",
        run: storage_command,
    },
    Command {
        name: "toolchain",
        run: toolchain_command,
    },
    Command {
        name: "--version",
        run: version,
    },
];

fn version(_: &[String]) -> Result<()> {
    println!("drydock {}", env!("CARGO_PKG_VERSION"));
    Ok(())
}

fn server_command(args: &[String]) -> Result<()> {
    run_plain(server::parse(args)?)
}

fn app_command(args: &[String]) -> Result<()> {
    run_plain(app::parse(args)?)
}

fn toolchain_command(args: &[String]) -> Result<()> {
    match toolchain::parse(args, |name| std::env::var_os(name))? {
        toolchain::Toolchain::Server(request) => run_plain(request),
        toolchain::Toolchain::Mac(request) => run_plain(request),
    }
}

fn storage_command(args: &[String]) -> Result<()> {
    match volume::parse(args)? {
        volume::Storage::Change(request) => run_plain(request),
        volume::Storage::List => {
            let runner = Runner::mac();
            let op = OpClient::from_environment().shielded_with(&runner);
            let store = OnePasswordStore::new(
                OpClient::from_environment()
                    .with_approvals(op.approvals())
                    .shielded_with(&runner),
            );
            let listed = volume::list(&store, &mut std::io::stdout().lock());
            if let Some(line) = op.approvals().line() {
                say(line);
            }
            listed
        }
    }
}

fn run_plain<A: server::Order>(request: server::Request<A>) -> Result<()> {
    let workdir = Workdir::from_environment()?;
    let cancel = Cancel::new();
    let runner = Runner::mac().with_cancel(&cancel);
    let op = OpClient::from_environment().shielded_with(&runner);
    let result = plan_and_run(&request, &workdir, &op, &runner, &cancel);
    // Unless a script reads the output, say how many 1Password approvals the run is expected to
    // have asked: the store's calls count into the client's.
    if !request.json
        && let Some(line) = op.approvals().line()
    {
        say(line);
    }
    result
}

// The plan, the one question and the run of an engine action.
fn plan_and_run<A: server::Order>(
    request: &server::Request<A>,
    workdir: &Workdir,
    op: &OpClient,
    runner: &Runner,
    cancel: &Cancel,
) -> Result<()> {
    let item = if request.action.reads_the_operator_item() {
        operator::read_item(op)?
    } else {
        Item::default()
    };
    let store = OnePasswordStore::new(
        OpClient::from_environment()
            .with_cancel(cancel)
            .with_approvals(op.approvals())
            .shielded_with(runner),
    );
    interrupt::install(cancel.clone())?;
    let engine = Engine::new(runner, &store, workdir, &item).with_op(op);
    let stdin = std::io::stdin();
    server::drive(
        request,
        runner,
        &engine,
        stdin.is_terminal(),
        &mut stdin.lock(),
        &mut std::io::stdout().lock(),
    )
}

/// No words call `screen`; the first word names a command, which gets the rest. A message that
/// reaches a person is printed with its control characters replaced, whatever it came from.
pub fn dispatch(
    args: &[String],
    commands: &[Command],
    screen: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let result = match args.split_first() {
        None => screen(),
        Some((word, rest)) => match commands.iter().find(|c| c.name == word) {
            Some(command) => (command.run)(rest),
            None => Err(Error::usage(format!("unknown command \"{word}\""))),
        },
    };
    result.map_err(|e| Error {
        message: plain(&e.message),
        ..e
    })
}
