//! apt and dpkg, run where nobody can answer a question, and run again for as long as another
//! program holds a lock of theirs: their own waiting covers dpkg's lock in apt-get alone, and
//! neither the package lists nor `dpkg --configure`.

use std::time::Duration;

use drydock_core::error::{Error, Result};
use drydock_core::process::{Cmd, Output, Program, Runner};

pub(crate) struct Apt<'a> {
    pub runner: &'a Runner,
    /// Before a taken lock is tried again.
    pub pause: Duration,
}

impl Apt<'_> {
    /// What `make` gives has to be safe to run again.
    pub fn unlocked(&self, make: impl Fn() -> Cmd) -> Result<Output> {
        loop {
            let output = self.runner.run(make())?;
            if !lock_taken(&output) {
                return Ok(output);
            }
            std::thread::sleep(self.pause);
        }
    }

    /// `unlocked`, where any other end than a good one is an error that begins with `failed`.
    pub fn done(&self, failed: &str, make: impl Fn() -> Cmd) -> Result<()> {
        let output = self.unlocked(make)?;
        if output.status == 0 {
            return Ok(());
        }
        Err(Error::failure(format!("{failed}: {}", last_line(&output))))
    }

    /// Finishes what a dpkg that was cut off left unpacked and not configured.
    pub fn configure(&self) -> Result<()> {
        self.done("dpkg was cut off before and could not be repaired", || {
            quiet("dpkg").args(["--force-confold", "--configure", "-a"])
        })
    }
}

/// apt or dpkg told that nobody is there to answer a question.
pub(crate) fn quiet(program: &str) -> Cmd {
    Cmd::new(Program::Env)
        .arg("DEBIAN_FRONTEND=noninteractive")
        .arg(program)
}

// What apt and dpkg say when another program holds a lock of theirs: their exit status is the one
// of any other failure.
fn lock_taken(output: &Output) -> bool {
    let said = String::from_utf8_lossy(&output.stderr);
    output.status != 0
        && [
            "Could not get lock",
            "Unable to lock",
            "Unable to acquire the dpkg",
            "frontend lock",
            "database lock",
        ]
        .iter()
        .any(|words| said.contains(words))
}

pub(crate) fn last_line(output: &Output) -> String {
    let said = String::from_utf8_lossy(&output.stderr);
    let last = said.lines().map(str::trim).rfind(|line| !line.is_empty());
    last.unwrap_or("it said nothing").to_owned()
}
