//! Signing in when `op` says that nobody is: `op signin`, once for all the calls that are refused
//! at the same time. The proof of a sign-in is the refused call, made again: `op signin` can end
//! with 0 while nobody is signed in.
//!
//! Read in the program of `op` 2.43.0: when it sees the app's integration, `op signin` asks the
//! app, whatever its standard output is. When it does not, which is also so when macOS keeps the
//! terminal from the app's data, it stops with a sentence if its standard output is a terminal
//! (without `-f` or `--raw` it prints no token there), and else signs in without the app, for a
//! token that drydock does not keep. So it gets the terminal, as by hand.
//!
//! ASSUMPTION, from 1Password's pages and what other projects saw (a real account must confirm):
//! one approval covers the calls after it, and `op` refuses a call for want of a sign-in before
//! it does anything.

use std::io::IsTerminal;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use drydock_core::error::{Error, Result};
use drydock_core::process::{Cmd, Program, Runner};

use super::first_line;

// What `op` says when it refuses a call because nobody is signed in. These are `op`'s words and
// may change: any other text is not taken for this.
const SIGNED_OUT: [&str; 2] = ["not currently signed in", "account is not signed in"];

// The remedies of 1Password's own page on the app's integration.
const REMEDIES: &str = "In the 1Password app, turn on Integrate with 1Password CLI, then restart \
the app. On macOS 27, also turn on \"Data shared by 1Password\" for your terminal in System \
Settings > Privacy & Security > Files & Folders, and reopen the terminal. To tell whether it is \
drydock, run op signin in a new terminal window";

pub(super) fn signed_out(stderr: &[u8]) -> bool {
    let stderr = String::from_utf8_lossy(stderr);
    SIGNED_OUT.iter().any(|text| stderr.contains(text))
}

// `op signin` itself failed; `said` is what it said, when drydock saw it.
fn failed(said: Option<&str>) -> Error {
    let said = said.map(|line| format!(" ({line})")).unwrap_or_default();
    Error::failure(format!(
        "could not sign in to 1Password: op signin failed{said}. {REMEDIES}"
    ))
}

/// The error when `op signin` ended well and the call was refused again with `stderr`.
pub(super) fn still_signed_out(stderr: &[u8]) -> Error {
    let stderr = String::from_utf8_lossy(stderr);
    let said = first_line(&stderr).unwrap_or_default();
    Error::failure(format!(
        "could not sign in to 1Password: op signin ended well, but op still refuses ({said}). \
         {REMEDIES}"
    ))
}

#[derive(Default)]
struct Attempts {
    made: u64,
    // Why the last one failed, when it did.
    failure: Option<String>,
}

/// The sign-ins made so far, shared by the clients that work at the same time.
#[derive(Clone, Default)]
pub struct Shared(Arc<Mutex<Attempts>>);

impl Shared {
    fn attempts(&self) -> std::sync::MutexGuard<'_, Attempts> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

// How one sign-in is made, with the client's runner and the time an unattended one gets.
type Ask = Box<dyn Fn(&Runner, Duration) -> Result<()>>;

/// How a client signs in.
pub struct SignIn {
    shared: Shared,
    ask: Ask,
}

impl SignIn {
    pub fn new(shared: Shared, ask: impl Fn(&Runner, Duration) -> Result<()> + 'static) -> SignIn {
        SignIn {
            shared,
            ask: Box::new(ask),
        }
    }

    /// A sign-in that nobody can be asked anything by, in a script or under an agent.
    pub fn unattended() -> SignIn {
        SignIn::new(Shared::default(), unattended)
    }

    /// On this process's terminal when standard input and error are one, else unattended.
    pub fn from_environment() -> SignIn {
        if std::io::stdin().is_terminal() && std::io::stderr().is_terminal() {
            SignIn::new(Shared::default(), |runner, _| attended(runner))
        } else {
            SignIn::unattended()
        }
    }

    // How many attempts there were before a call, which `after_refusal` is given.
    pub(super) fn seen(&self) -> u64 {
        self.shared.attempts().made
    }

    /// Signs in for a call that was refused, unless an attempt was made since `seen`: then that
    /// one answers, so calls refused together ask the person once.
    pub(super) fn after_refusal(&self, seen: u64, runner: &Runner, window: Duration) -> Result<()> {
        let mut attempts = self.shared.attempts();
        if attempts.made != seen {
            return match &attempts.failure {
                Some(message) => Err(Error::failure(message.clone())),
                None => Ok(()),
            };
        }
        let asked = (self.ask)(runner, window);
        attempts.made += 1;
        attempts.failure = asked.as_ref().err().map(|error| error.message.clone());
        asked
    }
}

fn signin() -> Cmd {
    Cmd::new(Program::Op).arg("signin")
}

/// `op signin` on the terminal, where the person sees and answers what it asks.
pub fn attended(runner: &Runner) -> Result<()> {
    match runner.run_asking(signin())? {
        0 => Ok(()),
        // What `op` said is on the terminal.
        _ => Err(failed(None)),
    }
}

// No standard input and an end after `window`, so a question cannot hold up a script.
fn unattended(runner: &Runner, window: Duration) -> Result<()> {
    let out = runner
        .run(signin().within(window))
        .map_err(|error| failed(Some(&error.message)))?;
    if out.status == 0 {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    Err(failed(first_line(&stderr)))
}
