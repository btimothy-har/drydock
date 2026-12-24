//! The page of what this Mac's sshd listens on, opened by `a` on Local: this Mac's Tailscale
//! address, or a custom IP address typed on a line.

use crossterm::event::KeyCode;
use drydock_core::types::ListenAddress;

use crate::engine::{AddressGiven, Mac};

use super::choice_list::Choice;
use super::draw::{VALUE_WIDTH, chars, right_aligned, rule};
use super::draw_plan_run::indented;

const LABELS: [&str; 2] = ["Listen on", "IP address"];
const LISTEN: usize = 0;
const IP: usize = 1;

/// What the Listen on row offers, in the order of its list.
const CHOICES: [&str; 2] = ["Tailscale address", "Custom IP"];

/// What the page asks of the screen after a key.
pub enum Heard {
    Nothing,
    Back,
    /// The list of the Listen on row is opened.
    List,
    /// The toolchain of this Mac, with what was chosen.
    Plan(Mac),
}

pub struct AddressPage {
    /// This Mac as it was read when the page opened: a read heard while it is open changes nothing.
    mac: Mac,
    custom: bool,
    typed: String,
    focus: usize,
    /// Why the last Enter was refused, until the next key.
    error: Option<String>,
}

impl AddressPage {
    /// The page for `mac`: Custom IP, with the address its file holds in the field, when the file
    /// holds one; else the Tailscale address.
    pub fn new(mac: Mac, held: Option<ListenAddress>) -> AddressPage {
        AddressPage {
            mac,
            custom: held.is_some(),
            typed: held.map(|address| address.to_string()).unwrap_or_default(),
            focus: LISTEN,
            error: None,
        }
    }

    // The IP address row is there only for a custom address.
    fn rows_shown(&self) -> usize {
        if self.custom { LABELS.len() } else { 1 }
    }

    pub fn key(&mut self, code: KeyCode, letter: Option<char>) -> Heard {
        self.error = None;
        let count = self.rows_shown();
        match (code, letter) {
            (KeyCode::Esc, _) => return Heard::Back,
            (KeyCode::Tab | KeyCode::Down, _) => self.focus = (self.focus + 1) % count,
            (KeyCode::BackTab | KeyCode::Up, _) => self.focus = (self.focus + count - 1) % count,
            (KeyCode::Enter, _) => return self.submit(),
            (_, Some(' ')) if self.focus == LISTEN => return Heard::List,
            (KeyCode::Backspace, _) if self.focus == IP => {
                self.typed.pop();
            }
            (_, Some(c)) if self.focus == IP && !c.is_control() => self.typed.push(c),
            _ => {}
        }
        Heard::Nothing
    }

    fn submit(&mut self) -> Heard {
        let typed = self.typed.trim();
        let address = match (self.custom, typed.is_empty()) {
            (false, _) => Ok(AddressGiven::Clear),
            (true, true) => Err("Give the IP address the ssh server listens on".to_owned()),
            (true, false) => ListenAddress::try_from(typed.to_owned()).map(AddressGiven::Set),
        };
        match address {
            Ok(address) => Heard::Plan(Mac {
                address,
                ..self.mac.clone()
            }),
            Err(why) => {
                self.focus = IP;
                self.error = Some(why);
                Heard::Nothing
            }
        }
    }

    pub fn header(&self) -> String {
        right_aligned(" drydock ─ SSH server address", "this Mac")
    }

    pub fn bar(&self) -> &'static str {
        match (self.focus, self.custom) {
            (LISTEN, false) => "Space choose   Enter plan   Esc back",
            (LISTEN, true) => "Tab next field   Space choose   Enter plan   Esc back",
            _ => "Tab next field   Enter plan   Esc back",
        }
    }

    pub fn rows(&self) -> Vec<String> {
        let mut rows = vec![rule()];
        rows.extend(indented(
            "The ssh server of this Mac listens on this Mac's Tailscale address, or on an IPv4 or IPv6 address of this Mac that you give.",
        ));
        rows.push(String::new());
        for (i, label) in LABELS.iter().take(self.rows_shown()).enumerate() {
            let shown = if i == LISTEN {
                CHOICES[usize::from(self.custom)].to_owned()
            } else {
                let skip = chars(&self.typed).saturating_sub(VALUE_WIDTH);
                let mut shown: String = self.typed.chars().skip(skip).collect();
                if i == self.focus {
                    shown.push('_');
                }
                shown
            };
            let lead = if i == self.focus { ">" } else { " " };
            rows.push(format!("{lead} {label:<12}{shown}"));
        }
        if let Some(error) = &self.error {
            rows.push(String::new());
            rows.extend(indented(error));
        }
        rows
    }
}

impl Choice for AddressPage {
    fn list_header(&self) -> String {
        right_aligned(" drydock ─ listen on", "this Mac")
    }

    fn list_note(&self) -> &'static str {
        "Enter chooses what the ssh server listens on."
    }

    fn choices(&self) -> Vec<String> {
        CHOICES.map(str::to_owned).to_vec()
    }

    fn choice_at(&self) -> usize {
        usize::from(self.custom)
    }

    fn choose(&mut self, at: usize) {
        self.custom = at == 1;
    }
}
