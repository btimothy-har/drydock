//! The threads that read 1Password, make the operator item and drive the engine. Leaving the screen
//! drops them: what they run is killed (a program on a runner without the handle, such as a
//! run's, is waited for) and they are waited for, so no `op` or program of a plan outlives the
//! screen.

use std::sync::mpsc::Receiver;
use std::thread::{self, JoinHandle};

use drydock_core::process::Cancel;

use super::{Door, SignInRequest};
use crate::cloudflare::Zones;
use crate::toolchain_pin::MainPin;

pub struct Workers {
    door: Door,
    // Taken once, by the screen's loop.
    sign_ins: Option<Receiver<SignInRequest>>,
    cancel: Cancel,
    zones: Zones,
    main_pin: MainPin,
    threads: Vec<JoinHandle<()>>,
}

impl Default for Workers {
    fn default() -> Workers {
        let (door, sign_ins) = Door::new();
        Workers {
            door,
            sign_ins: Some(sign_ins),
            cancel: Cancel::default(),
            zones: Zones::default(),
            main_pin: MainPin::default(),
            threads: Vec::new(),
        }
    }
}

impl Workers {
    pub fn new() -> Workers {
        Workers::default()
    }

    /// What every worker's client signs in through.
    pub fn door(&self) -> Door {
        self.door.clone()
    }

    /// Where the workers' sign-ins arrive: once. Drop it before the workers.
    pub fn sign_ins(&mut self) -> Option<Receiver<SignInRequest>> {
        self.sign_ins.take()
    }

    /// What Cloudflare said of the token lately, which every plan, run and read of the screen
    /// shares.
    pub fn zones(&self) -> Zones {
        self.zones.clone()
    }

    /// A fresh read of main's toolchain pin for a plan, kept for the run that follows it: a
    /// screen left open reads main again at each plan, never a pin of days before.
    pub fn plan_main_pin(&mut self) -> MainPin {
        self.main_pin = MainPin::default();
        self.main_pin.clone()
    }

    /// The read of main the last plan made, which its run shares.
    pub fn main_pin(&self) -> MainPin {
        self.main_pin.clone()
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
