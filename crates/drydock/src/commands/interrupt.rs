//! Ctrl-C in a plain command that changes something: while the plan is made it cancels the work
//! and the command ends with nothing changed; once a run begins it never cuts a step, it stops
//! the run after the step that is running, or before the first step while drydock is still
//! getting ready.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;

use drydock_core::error::{Error, Result};
use drydock_core::process::{Cancel, Runner};
use signal_hook::consts::SIGINT;
use signal_hook::iterator::Signals;
use signal_hook::low_level::emulate_default_handler;

use super::say;

const FIRST: &str = "drydock: Ctrl-C: stopping after this step; drydock never cuts a step halfway";
const AGAIN: &str = "drydock: Ctrl-C again: still waiting for this step to finish; nothing is cut";
const FIRST_BEFORE: &str =
    "drydock: Ctrl-C: stopping before the first step; nothing has been changed";
const AGAIN_BEFORE: &str =
    "drydock: Ctrl-C again: still waiting for the preparation to finish; nothing is changed";
const PLAN_STOPPED: &str = "drydock: Ctrl-C: stopping; nothing has been changed";

/// What a Ctrl-C that stopped the plan ends the command with: the status a shell gives a
/// process killed by it.
const EXIT_INTERRUPTED: i32 = 130;

static RUNNING: AtomicBool = AtomicBool::new(false);
static ASKED: AtomicBool = AtomicBool::new(false);
static PREPARING: AtomicBool = AtomicBool::new(false);
static PLANNING: Planning = Planning::new();

/// Whether the plan is being made. A cancel for it is sent through `interrupt`, which holds the
/// flag while it cancels, so `set(false)` returns only once a cancel in flight has landed: it
/// can never land after the plan, on the runner of the run, whose programs it would kill.
#[derive(Default)]
pub struct Planning(Mutex<bool>);

impl Planning {
    pub const fn new() -> Planning {
        Planning(Mutex::new(false))
    }

    // A panic in a cancel must not turn every later `set` into one: the flag is a bool.
    fn flag(&self) -> MutexGuard<'_, bool> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set(&self, on: bool) {
        *self.flag() = on;
    }

    /// Runs `cancel` when the plan is being made, and says whether it did.
    pub fn interrupt(&self, cancel: impl FnOnce()) -> bool {
        let on = self.flag();
        if *on {
            cancel();
        }
        *on
    }
}

/// What a Ctrl-C does while the plan is made: the cancel comes before any print, so that
/// nothing, a print that stalls included, stands between the Ctrl-C and it. `tell` is given
/// the words for the person.
pub fn stop_the_plan(cancel: &Cancel, tell: impl FnOnce(&str)) {
    let again = ASKED.swap(true, Ordering::SeqCst);
    cancel.cancel();
    tell(if again { AGAIN_BEFORE } else { PLAN_STOPPED });
}

/// Takes Ctrl-C from the process. While the plan is made (`planning`) it cancels `cancel`, so
/// the plan ends in an error and the work folder is cleared as it unwinds. Before that and until
/// `begin_run` it does what Ctrl-C does without this (nothing has been changed yet, and no
/// state is on disk).
pub fn install(cancel: Cancel) -> Result<()> {
    let mut signals = Signals::new([SIGINT])
        .map_err(|e| Error::failure(format!("cannot watch for Ctrl-C: {e}")))?;
    thread::spawn(move || {
        for _ in signals.forever() {
            let stopped_the_plan =
                PLANNING.interrupt(|| stop_the_plan(&cancel, |words| say(words)));
            if stopped_the_plan {
                continue;
            }
            if RUNNING.load(Ordering::SeqCst) {
                let again = ASKED.swap(true, Ordering::SeqCst);
                let said = match (PREPARING.load(Ordering::SeqCst), again) {
                    (false, true) => AGAIN,
                    (false, false) => FIRST,
                    (true, true) => AGAIN_BEFORE,
                    (true, false) => FIRST_BEFORE,
                };
                say(said);
            } else {
                let _ = emulate_default_handler(SIGINT);
            }
        }
    });
    Ok(())
}

/// The plan is being made (`on`), or is not.
pub fn planning(on: bool) {
    PLANNING.set(on);
}

/// What the command ends with when a Ctrl-C stopped the plan.
pub fn stopped() -> Error {
    Error {
        code: EXIT_INTERRUPTED,
        message: "stopped by Ctrl-C: nothing was changed".to_owned(),
    }
}

/// From here a Ctrl-C asks for the run to stop after its step, and the programs `runner` starts
/// no longer receive it. Never undone: a plain command runs once per process.
pub fn begin_run(runner: &Runner) {
    runner.shield();
    RUNNING.store(true, Ordering::SeqCst);
}

/// The run is getting ready and has changed nothing: a stop now ends it before the first step.
/// Only a run that says so is worded this way; one that writes before its first step is not.
pub fn preparing() {
    PREPARING.store(true, Ordering::SeqCst);
}

/// The run has started a step: from here a stop waits for that step, not for the preparation.
pub fn step_started() {
    PREPARING.store(false, Ordering::SeqCst);
}

/// Whether a Ctrl-C has asked for the run to stop: the engine's `stop`.
pub fn asked() -> bool {
    ASKED.load(Ordering::SeqCst)
}
