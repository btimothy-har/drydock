//! Signing in when `op` says that nobody is: `op signin`, once for all the calls that are refused
//! at the same time. The proof of a sign-in is the refused call, made again: `op signin` can end
//! with 0 while nobody is signed in.
//!
//! ASSUMPTION, from the help page of `op` 2.43.0, 1Password's pages and what other projects saw
//! (a real account must confirm): with the app's integration on, `op signin` asks in a window of
//! the app, and one approval covers the calls after it; what it asks in the terminal, such as
//! which account, it asks on standard error or on the terminal itself, never on standard output,
//! which is for `eval`; and `op` refuses a call for want of a sign-in before it does anything.

use std::io::IsTerminal;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use drydock_core::error::{Error, Result};
use drydock_core::process::{Cmd, Program, Runner};

// What `op` says when it refuses a call because nobody is signed in. These are `op`'s words and
// may change: any other text is not taken for this.
const SIGNED_OUT: [&str; 2] = ["not currently signed in", "account is not signed in"];

const FAILED: &str = "could not sign in to 1Password: open and unlock the 1Password app, \
turn on Integrate with 1Password CLI in its developer settings, and with several accounts set \
OP_ACCOUNT in your shell; then try again";

pub(super) fn signed_out(stderr: &[u8]) -> bool {
    let stderr = String::from_utf8_lossy(stderr);
    SIGNED_OUT.iter().any(|text| stderr.contains(text))
}

/// The error of a sign-in that did not do it, with what `op` said when drydock saw it.
pub(super) fn failed(said: Option<&str>) -> Error {
    Error::failure(match said {
        Some(line) => format!("{FAILED} (op signin: {line})"),
        None => FAILED.to_owned(),
    })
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
    Err(failed(
        stderr.lines().map(str::trim).find(|l| !l.is_empty()),
    ))
}
