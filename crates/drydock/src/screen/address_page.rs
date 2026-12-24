//! The page of the address of this Mac's sshd, opened by `a` on Local: one line typed, a specific
//! IP address, or nothing for this Mac's Tailscale address.

use crossterm::event::KeyCode;
use drydock_core::types::ListenAddress;

use crate::engine::{AddressGiven, Mac};

use super::draw::{VALUE_WIDTH, chars, right_aligned, rule};
use super::draw_plan_run::indented;

const LABEL: &str = "SSH server address";

/// What the page asks of the screen after a key.
pub enum Heard {
    Nothing,
    Back,
    /// The toolchain of this Mac, with the address typed.
    Plan(Mac),
}

pub struct AddressPage {
    /// This Mac as it was read when the page opened: a read heard while it is open changes nothing.
    mac: Mac,
    typed: String,
    /// Why the last Enter was refused, until the next key.
    error: Option<String>,
}

impl AddressPage {
    /// The page for `mac`, with the address its file holds, if any, in the field.
    pub fn new(mac: Mac, held: Option<ListenAddress>) -> AddressPage {
        AddressPage {
            mac,
            typed: held.map(|address| address.to_string()).unwrap_or_default(),
            error: None,
        }
    }

    pub fn key(&mut self, code: KeyCode, letter: Option<char>) -> Heard {
        self.error = None;
        match (code, letter) {
            (KeyCode::Esc, _) => return Heard::Back,
            (KeyCode::Backspace, _) => {
                self.typed.pop();
            }
            (KeyCode::Enter, _) => return self.submit(),
            (_, Some(c)) if !c.is_control() => self.typed.push(c),
            _ => {}
        }
        Heard::Nothing
    }

    // Nothing typed gives the address back to Tailscale.
    fn submit(&mut self) -> Heard {
        let typed = self.typed.trim();
        let address = if typed.is_empty() {
            Ok(AddressGiven::Clear)
        } else {
            ListenAddress::try_from(typed.to_owned()).map(AddressGiven::Set)
        };
        match address {
            Ok(address) => Heard::Plan(Mac {
                address,
                ..self.mac.clone()
            }),
            Err(why) => {
                self.error = Some(why);
                Heard::Nothing
            }
        }
    }

    pub fn header(&self) -> String {
        right_aligned(" drydock ─ SSH server address", "this Mac")
    }

    pub fn bar(&self) -> &'static str {
        "Enter plan   Esc back"
    }

    pub fn rows(&self) -> Vec<String> {
        let mut rows = vec![rule()];
        rows.extend(indented(
            "The ssh server of this Mac listens on one address of this Mac, IPv4 or IPv6. Leave it empty for this Mac's Tailscale address.",
        ));
        rows.push(String::new());
        let skip = chars(&self.typed).saturating_sub(VALUE_WIDTH);
        let shown: String = self.typed.chars().skip(skip).collect();
        rows.push(format!("  {LABEL:<21}{shown}_"));
        if let Some(error) = &self.error {
            rows.push(String::new());
            rows.extend(indented(error));
        }
        rows
    }
}
