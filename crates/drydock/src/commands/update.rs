//! `drydock update`: replaces the drydock that is running with the newest release, by running
//! the `install.sh` this program carries, so both follow one set of rules. It needs no
//! 1Password, no server and no setup.

use std::fs;
use std::path::Path;

use drydock_core::error::{Error, Result};
use drydock_core::process::{Cmd, Program, Runner};

use super::help::usage;

// The script that was built in, never one fetched when it runs.
const INSTALL: &str = include_str!("../../../../install.sh");

/// `drydock update` takes no words; one is most likely the name of a server.
pub fn parse(args: &[String]) -> Result<()> {
    match args.first() {
        None => Ok(()),
        Some(name) if !name.starts_with('-') => Err(Error::usage(format!(
            "drydock update updates drydock on this Mac and takes no name. To update a server: drydock server update {name}"
        ))),
        Some(_) => Err(usage("update", args)),
    }
}

/// Replaces `program`, or the file it links to, with a release newer than `version`.
/// `release` says whether this drydock is a release build: one built from a clone is left alone.
pub fn run(release: bool, program: &Path, version: &str, runner: &Runner) -> Result<()> {
    if !release {
        return Err(Error::failure(
            "this drydock was built from a clone, so a release does not replace it. To update it, run `git pull` in the clone, then `cargo build --release --manifest-path crates/drydock/Cargo.toml`",
        ));
    }
    let program = fs::canonicalize(program).map_err(|e| {
        Error::failure(format!(
            "cannot find the drydock that is running, {}: {e}",
            program.display()
        ))
    })?;
    let script = Cmd::new(Program::Sh)
        .args(["-c", INSTALL, "drydock-update"])
        .arg(&program)
        .arg(version)
        .arg(runner.program(Program::Curl));
    match runner.run_attached(script)? {
        0 => Ok(()),
        _ => Err(Error::failure("the update did not finish")),
    }
}
