//! What one run of `plan` or `apply` collects: the steps, the notes and the one failure, which
//! are printed once, at the end, as the compact JSON of an `Outcome`.

use std::io::Write;

use drydock_core::error::{Error, Result};
use drydock_core::request::{Did, DoneStep, Failure, Outcome, WireVersion};
use drydock_core::types::{AppName, StepName, Uid};

#[derive(Debug, Default)]
pub struct Report {
    pub steps: Vec<DoneStep>,
    pub notes: Vec<String>,
    pub failed: Option<Failure>,
}

fn step_name(word: &str) -> StepName {
    StepName::try_from(word.to_owned()).expect("a step word is a valid step name")
}

impl Report {
    pub fn step(&mut self, step: &str, did: Did) {
        self.step_for(step, None, did, None);
    }

    pub fn step_for(&mut self, step: &str, app: Option<&AppName>, did: Did, uid: Option<Uid>) {
        self.steps.push(DoneStep {
            step: step_name(step),
            app: app.cloned(),
            did,
            uid,
        });
    }

    pub fn note(&mut self, text: impl Into<String>) {
        self.notes.push(text.into());
    }

    /// Records the failure under `step` and returns the error that ends the phase, so the
    /// runner keeps this step in place of the phase's name.
    pub fn stop(&mut self, step: &str, message: impl Into<String>) -> Error {
        let message = message.into();
        self.failed = Some(Failure {
            step: step_name(step),
            app: None,
            message: message.clone(),
        });
        Error::failure(message)
    }

    /// Runs one phase; an error ends the run as the failure of `phase` unless the phase
    /// named a step of its own. Says whether the phase went through.
    pub fn run(&mut self, phase: &str, f: impl FnOnce(&mut Report) -> Result<()>) -> bool {
        match f(self) {
            Ok(()) => true,
            Err(error) => {
                if self.failed.is_none() {
                    self.failed = Some(Failure {
                        step: step_name(phase),
                        app: None,
                        message: error.message,
                    });
                }
                false
            }
        }
    }

    /// Prints the document: one line, and the run's exit code, which is 0 for any document.
    pub fn print(self, out: &mut impl Write) -> Result<i32> {
        let outcome = Outcome {
            version: WireVersion,
            steps: self.steps,
            notes: self.notes,
            failed: self.failed,
        };
        let line = serde_json::to_string(&outcome)?;
        writeln!(out, "{line}").map_err(|_| Error::failure("cannot write the output"))?;
        Ok(0)
    }
}
