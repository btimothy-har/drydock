//! The first-start form: five fields typed by hand, one of them in focus; the last is optional.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drydock_core::process::Secret;

use crate::vendor::Check;

use super::{FirstStart, Step};

pub const LABELS: [&str; 5] = [
    "Vultr API key",
    "Vultr private network",
    "Tailscale client id",
    "Tailscale client secret",
    "Cloudflare API token",
];

// The fields before it must all be filled.
const REQUIRED: usize = 4;

/// The optional field.
pub const CLOUDFLARE: usize = 4;

// The fields whose typing is never drawn.
pub const MASKED: [usize; 3] = [0, 3, 4];

pub const HINTS: [&str; 5] = [
    "",
    "(its name in your Vultr account)",
    "",
    "",
    "(optional: for public addresses)",
];

#[derive(Default)]
pub struct Form {
    pub values: [String; 5],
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

    // The Cloudflare token may stay empty: then there is no Cloudflare.
    fn create(&mut self) -> Step {
        let [key, network, id, secret, cloudflare] = &self.values;
        let cloudflare = (!cloudflare.is_empty()).then(|| Secret::token(cloudflare.clone()));
        match (Secret::text(key.clone()), Secret::text(secret.clone())) {
            (Ok(vultr_api_key), Ok(tailscale_client_secret))
                if !network.is_empty() && !id.is_empty() =>
            {
                match cloudflare.transpose() {
                    Ok(cloudflare) => Step::Create(FirstStart {
                        vultr_api_key,
                        vultr_network: network.clone(),
                        tailscale_client_id: id.clone(),
                        tailscale_client_secret,
                        cloudflare,
                    }),
                    Err(error) => {
                        self.failure = Some(format!("{}: {}", LABELS[CLOUDFLARE], error.message));
                        Step::Stay
                    }
                }
            }
            _ => {
                self.missing = (0..REQUIRED)
                    .filter(|i| self.values[*i].is_empty())
                    .map(|i| LABELS[i])
                    .collect();
                Step::Stay
            }
        }
    }
}
