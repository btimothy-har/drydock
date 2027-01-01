//! The screen's sign-in. A worker that `op` refuses asks the screen's own thread, which hands the
//! terminal to `op signin`: a question it asks there is seen and answered, and the screen reads
//! no key meanwhile.

use std::sync::mpsc::{self, Receiver, Sender};

use drydock_core::error::{Error, Result};

use crate::op::sign_in::{Shared, SignIn};

/// One worker waiting for a sign-in.
pub struct SignInRequest(Sender<Result<()>>);

impl SignInRequest {
    pub fn answer(self, signed_in: Result<()>) {
        // A worker that is gone has nothing left to hear.
        let _ = self.0.send(signed_in);
    }
}

/// What the workers' clients sign in through; every clone shares one sign-in.
#[derive(Clone)]
pub struct Door {
    shared: Shared,
    ask: Sender<SignInRequest>,
}

impl Door {
    /// The door and where its requests arrive. Dropping the requests refuses every worker that
    /// waits and any after it, so it must go before the workers are waited for.
    pub fn new() -> (Door, Receiver<SignInRequest>) {
        let (ask, asked) = mpsc::channel();
        let door = Door {
            shared: Shared::default(),
            ask,
        };
        (door, asked)
    }

    pub fn sign_in(&self) -> SignIn {
        let ask = self.ask.clone();
        SignIn::new(self.shared.clone(), move |_, _| {
            let gone = || Error::failure("drydock is closing");
            let (done, answer) = mpsc::channel();
            ask.send(SignInRequest(done)).map_err(|_| gone())?;
            answer.recv().map_err(|_| gone())?
        })
    }
}
