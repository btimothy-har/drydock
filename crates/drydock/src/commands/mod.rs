//! Which plain command a command line asks for, and what a command that changes something needs
//! from this machine.

pub mod app;
pub mod ask;
pub mod completion;
pub mod describe;
pub mod help;
pub mod interrupt;
pub mod list;
pub mod server;
pub mod toolchain;
pub mod update;
pub mod volume;

use std::fmt::Display;
use std::io::{ErrorKind, IsTerminal, Write};

use drydock_core::error::{Error, Result};
use drydock_core::process::{Cancel, Runner};

use self::help::Named;
use crate::engine::Engine;
use crate::op::{Item, OpClient};
use crate::operator;
use crate::remote::plain;
use crate::store::OnePasswordStore;
use crate::workdir::Workdir;

/// Writes a line to standard error. A standard error that cannot be written to loses the line:
/// `eprintln!` would panic, and a panic in the signal thread must not end a run.
pub fn say(line: impl Display) {
    let _ = writeln!(std::io::stderr(), "{line}");
}

fn version(_: &[String]) -> Result<()> {
    println!("drydock {}", env!("CARGO_PKG_VERSION"));
    Ok(())
}

fn update_command(args: &[String]) -> Result<()> {
    update::parse(args)?;
    let program = std::env::current_exe()
        .map_err(|e| Error::failure(format!("cannot tell where drydock is: {e}")))?;
    update::run(
        crate::server_tree::release().is_some(),
        &program,
        env!("CARGO_PKG_VERSION"),
        &Runner::mac(),
    )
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
        volume::Storage::List => volume::list(&store_to_read(), &mut std::io::stdout().lock()),
    }
}

fn list_command(args: &[String]) -> Result<()> {
    let json = list::parse(args)?;
    list::list(&store_to_read(), json, &mut std::io::stdout().lock())
}

fn store_to_read() -> OnePasswordStore {
    OnePasswordStore::new(OpClient::from_environment().shielded_with(&Runner::mac()))
}

fn run_plain<A: server::Order>(request: server::Request<A>) -> Result<()> {
    let workdir = Workdir::from_environment()?;
    let cancel = Cancel::new();
    let runner = Runner::mac().with_cancel(&cancel);
    let op = OpClient::from_environment().shielded_with(&runner);
    plan_and_run(&request, &workdir, &op, &runner, &cancel)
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

fn help_command(args: &[String]) -> Result<()> {
    print_help(args)
}

fn completion_command(args: &[String]) -> Result<()> {
    print(&completion::script(args)?)
}

fn print_help(args: &[String]) -> Result<()> {
    print(&help::text(args)?)
}

// To standard output. A reader that has enough and closes it, such as `head`, is no failure.
fn print(text: &str) -> Result<()> {
    match writeln!(std::io::stdout(), "{text}") {
        Err(e) if e.kind() != ErrorKind::BrokenPipe => {
            Err(Error::failure(format!("cannot write the output: {e}")))
        }
        _ => Ok(()),
    }
}

/// No words call `screen`; a line that asks for help anywhere gets it, and nothing else of it is
/// done; else its first words name a command of `COMMANDS`. A message that reaches a person is
/// printed with its control characters replaced, whatever it came from.
pub fn dispatch(args: &[String], screen: impl FnOnce() -> Result<()>) -> Result<()> {
    let result = match args.split_first() {
        None => screen(),
        Some(_) if help::is_asked(args) => print_help(args),
        Some((word, rest)) => match help::named(word, rest) {
            Named::Unknown(words, group) => Err(help::unknown(&words, group)),
            named @ (Named::Command(command) | Named::Group(command)) => {
                (command.run)(rest).map_err(|e| told_where_to_read(e, &named))
            }
        },
    };
    result.map_err(|e| Error {
        message: plain(&e.message),
        ..e
    })
}

// A mistake in the command line names the help of its command.
fn told_where_to_read(error: Error, named: &Named) -> Error {
    // `help` says itself where to read more.
    let of_help = matches!(named, Named::Command(command) if command.name == "help");
    if of_help || error.code != Error::usage("").code {
        return error;
    }
    Error::usage(format!("{}\n{}", error.message, help::pointer(named)))
}
