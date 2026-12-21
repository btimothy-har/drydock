//! What a run reports, one event at a time. The screen draws them; a plain command prints
//! each as one JSON line with `--json`.

use std::fmt;

use serde::{Deserialize, Serialize};

use super::plan::word;
use crate::remote::plain;

/// What drydock does before the first step, as the run page's prepare row and the plain command
/// say it.
pub const PREPARING: &str = "read 1Password, plan; nothing changes";

// The most lines of one step that are reported; the earlier ones are counted.
const OUTPUT_LINES: usize = 200;

/// `step` is the index of the step in `Plan::steps`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
pub enum Event {
    /// Sent when a new server, a destroy or an app add or remove begins to prepare its steps,
    /// which is first unless the plan leads with the record of what a killed run left: from here
    /// until the first step starts drydock takes its lock, reads 1Password and has OpenTofu plan,
    /// and changes nothing (an app add writes its entry once the stop is checked, just before
    /// its first step starts, as a new server does).
    Preparing,
    StepStarted {
        step: usize,
    },
    StepDone {
        step: usize,
    },
    StepFailed {
        step: usize,
        message: String,
    },
    /// A step drydock could not take and leaves to a person: the run goes on, and a note says what
    /// to do.
    StepByHand {
        step: usize,
    },
    /// A line a step's program said, for the screen's output page and for `--json`. The lines of
    /// a step arrive together when its program ends, not while it runs. No secret is in one: a
    /// source reports only text its program words from names and ids, never an input or a
    /// value it was given (the list of kinds in `tofu` gives the reason for each one it takes).
    Output {
        step: usize,
        line: String,
    },
    /// What the person must know or do, such as a step drydock cannot take: told when the run
    /// reaches it or, for what follows the run, after it.
    Note {
        message: String,
    },
    Finished {
        ending: Ending,
    },
}

impl Event {
    /// The `Output` events of what a step's program said: blank lines dropped, control
    /// characters replaced, and when there are more than 200 lines the last 200, led by one
    /// line that counts the others.
    pub fn output(step: usize, said: Vec<String>) -> Vec<Event> {
        let mut lines: Vec<String> = said
            .iter()
            .filter(|line| !line.trim().is_empty())
            .map(|line| plain(line))
            .collect();
        if let Some(dropped) = lines.len().checked_sub(OUTPUT_LINES).filter(|n| *n > 0) {
            lines.drain(..dropped);
            lines.insert(0, format!("… {dropped} earlier lines"));
        }
        lines
            .into_iter()
            .map(|line| Event::Output { step, line })
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ending {
    Done,
    Failed,
    /// Stopped at the person's word: after a step, or before the first with nothing changed.
    Stopped,
}

impl fmt::Display for Ending {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        word(self, f)
    }
}
