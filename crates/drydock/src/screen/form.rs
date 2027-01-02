//! The first-start form: six fields typed by hand, one of them in focus; the last is optional.
//! The region can also be picked from Vultr's list.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drydock_core::process::Secret;

use crate::vendor::Check;

use super::{FirstStart, Step, Wanted};

pub const LABELS: [&str; 6] = [
    "Vultr API key",
    "Default region",
    "Vultr private network",
    "Tailscale client id",
    "Tailscale client secret",
    "Cloudflare API token",
];

const KEY: usize = 0;

/// The field that Space fills from Vultr's list.
pub const REGION: usize = 1;

const TAILSCALE_SECRET: usize = 4;

// The fields before it must all be filled.
const REQUIRED: usize = 5;

/// The optional field.
pub const CLOUDFLARE: usize = 5;

// The fields whose typing is never drawn.
pub const MASKED: [usize; 3] = [KEY, TAILSCALE_SECRET, CLOUDFLARE];

pub const HINTS: [&str; 6] = [
    "",
    "(Space lists Vultr's regions)",
    "(its name in your Vultr account)",
    "",
    "",
    "(optional: for public addresses)",
];

#[derive(Default)]
pub struct Form {
    pub values: [String; 6],
    pub focus: usize,
    /// Labels of the required fields left empty by the last Ctrl-s, until the next key.
    pub missing: Vec<&'static str>,
    /// Why the last creation failed, until the next key.
    pub failure: Option<String>,
    /// Why there is no list of regions to pick from, until the next key.
    pub error: Option<String>,
    // How many lists were asked for: an answer for an earlier one, read with another key, is not
    // the one waited for.
    lists: u64,
    /// The lines of the read-only checks: all ok while the item is made, else with the failures,
    /// until the next key.
    pub checks: Vec<Check>,
}

impl Form {
    pub fn key(&mut self, key: &KeyEvent) -> Step {
        self.missing.clear();
        self.failure = None;
        self.error = None;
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
            KeyCode::Char(' ') if self.focus == REGION && !held => return self.list(),
            KeyCode::Char(c) if !held && !c.is_control() => self.values[self.focus].push(c),
            _ => {}
        }
        Step::Stay
    }

    // Vultr's regions, read with the key as it stands in the form: there is no item with it yet.
    fn list(&mut self) -> Step {
        let Ok(key) = Secret::text(self.values[KEY].clone()) else {
            self.error = Some(
                "Give the Vultr API key first: the regions are read from Vultr with it".to_owned(),
            );
            return Step::Stay;
        };
        self.lists += 1;
        Step::ListFirst {
            wanted: Wanted::FirstRegions { list: self.lists },
            key,
        }
    }

    // The Cloudflare token may stay empty: then there is no Cloudflare.
    fn create(&mut self) -> Step {
        let [key, region, network, id, secret, cloudflare] = &self.values;
        let cloudflare = (!cloudflare.is_empty()).then(|| Secret::token(cloudflare.clone()));
        match (Secret::text(key.clone()), Secret::text(secret.clone())) {
            (Ok(vultr_api_key), Ok(tailscale_client_secret))
                if !region.is_empty() && !network.is_empty() && !id.is_empty() =>
            {
                match cloudflare.transpose() {
                    Ok(cloudflare) => Step::Create(FirstStart {
                        vultr_api_key,
                        region: region.clone(),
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
