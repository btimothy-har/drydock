//! The first-start form: four fields typed by hand, one of them in focus.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drydock_core::process::Secret;

use crate::vendor::Check;

use super::{FirstStart, Step};

pub const LABELS: [&str; 4] = [
    "Vultr API key",
    "Vultr private network",
    "Tailscale client id",
    "Tailscale client secret",
];

// The two fields whose typing is never drawn.
pub const MASKED: [usize; 2] = [0, 3];

pub const HINTS: [&str; 4] = ["", "(its name in your Vultr account)", "", ""];

#[derive(Default)]
pub struct Form {
    pub values: [String; 4],
    pub focus: usize,
    /// Labels of the required fields left empty by the last Ctrl-s, until the next key.
    pub missing: Vec<&'static str>,
    /// Why the last creation failed, until the next key.
    pub failure: Option<String>,
    /// The lines of the read-only checks: all ok while the item is made, else with the failures,
    /// until the next key.
    pub checks: Vec<Check>,
}

impl Form {
    pub fn key(&mut self, key: &KeyEvent) -> Step {
        self.missing.clear();
        self.failure = None;
        self.checks.clear();
        let held = key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        match key.code {
            KeyCode::Esc => return Step::Quit,
            KeyCode::Tab => self.focus = (self.focus + 1) % LABELS.len(),
            KeyCode::BackTab => self.focus = (self.focus + LABELS.len() - 1) % LABELS.len(),
            KeyCode::Backspace => {
                self.values[self.focus].pop();
            }
            KeyCode::Char('s') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                return self.create();
            }
            KeyCode::Char(c) if !held && !c.is_control() => self.values[self.focus].push(c),
            _ => {}
        }
        Step::Stay
    }

    fn create(&mut self) -> Step {
        let [key, network, id, secret] = &self.values;
        match (Secret::text(key.clone()), Secret::text(secret.clone())) {
            (Ok(vultr_api_key), Ok(tailscale_client_secret))
                if !network.is_empty() && !id.is_empty() =>
            {
                Step::Create(FirstStart {
                    vultr_api_key,
                    vultr_network: network.clone(),
                    tailscale_client_id: id.clone(),
                    tailscale_client_secret,
                })
            }
            _ => {
                self.missing = (0..LABELS.len())
                    .filter(|i| self.values[*i].is_empty())
                    .map(|i| LABELS[i])
                    .collect();
                Step::Stay
            }
        }
    }
}
