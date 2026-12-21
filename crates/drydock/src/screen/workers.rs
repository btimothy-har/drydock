//! The threads that read 1Password, make the operator item and drive the engine. Leaving the screen
//! drops them: what they run is killed (a program on a runner without the handle, such as a
//! run's, is waited for) and they are waited for, so no `op` or program of a plan outlives the
//! screen.

use std::thread::{self, JoinHandle};

use drydock_core::process::Cancel;

use crate::op::Approvals;

#[derive(Default)]
pub struct Workers {
    cancel: Cancel,
    approvals: Approvals,
    threads: Vec<JoinHandle<()>>,
}

impl Workers {
    pub fn new() -> Workers {
        Workers::default()
    }

    /// What every `op` call of every worker adds to: the screen is one terminal session.
    pub fn approvals(&self) -> Approvals {
        self.approvals.clone()
    }

    /// Runs `work` on its own thread; it is handed the handle that dropping the workers cancels.
    pub fn spawn(&mut self, work: impl FnOnce(Cancel) + Send + 'static) {
        let cancel = self.cancel.clone();
        self.threads.push(thread::spawn(move || work(cancel)));
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        self.cancel.cancel();
        for thread in self.threads.drain(..) {
            // A worker that panicked has nothing left to wait for.
            let _ = thread.join();
        }
    }
}
