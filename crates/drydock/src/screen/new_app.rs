//! The add-app form: the app's name, the port it listens on, and its private and public names.

use std::num::IntErrorKind;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drydock_core::paths::{PORT_MAX, PORT_MIN};
use drydock_core::types::{AppName, Port, ServerName};

use crate::engine::{Action, free_port};

use super::{Home, Step};

pub const LABELS: [&str; 4] = ["App name", "Port", "Private name", "Public name"];
pub const HINTS: [&str; 4] = ["", "", "(empty: not private)", "(empty: not public)"];

/// A port no app of `server` on Home has, for the form to start with.
pub fn free_port_on(home: &Home, server: &ServerName) -> Option<Port> {
    let taken = home
        .servers
        .iter()
        .filter(|row| row.name == server.as_str())
        .flat_map(|row| row.apps.iter().map(|app| app.port));
    free_port(server, taken)
}

pub struct NewApp {
    pub server: ServerName,
    pub values: [String; 4],
    // Whether a key changed the Port field: an untouched one is only the offer, and goes on as no
    // port, so the engine chooses (the held entry's when the app is already in the record).
    port_edited: bool,
    pub focus: usize,
    /// Why the last Enter was refused, until the next key.
    pub error: Option<String>,
}

// What was typed, or why it is not a name: an empty one is no name for an optional field.
fn optional<T: TryFrom<String, Error = String>>(text: &str) -> Result<Option<T>, String> {
    if text.is_empty() {
        return Ok(None);
    }
    T::try_from(text.to_owned()).map(Some)
}

fn port_of(text: &str) -> Result<Port, String> {
    if text.is_empty() {
        return Err("Give the port the app listens on".to_owned());
    }
    let number: u32 = match text.parse() {
        Ok(number) => number,
        // Digits that overflow are a number, only not one a port can be.
        Err(error) if *error.kind() == IntErrorKind::PosOverflow => {
            return Err(format!("port {text} must be {PORT_MIN}-{PORT_MAX}"));
        }
        Err(_) => return Err(format!("port {text:?} must be a number")),
    };
    Port::try_from(number)
}

impl NewApp {
    /// The form for an app on `server`, with `port` in the Port field when one is free.
    pub fn new(server: ServerName, port: Option<Port>) -> NewApp {
        let port = port.map(|port| port.to_string()).unwrap_or_default();
        NewApp {
            server,
            values: [String::new(), port, String::new(), String::new()],
            port_edited: false,
            focus: 0,
            error: None,
        }
    }

    pub fn key(&mut self, key: &KeyEvent) -> Step {
        self.error = None;
        let held = key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        match key.code {
            KeyCode::Tab | KeyCode::Down => self.focus = (self.focus + 1) % LABELS.len(),
            KeyCode::BackTab | KeyCode::Up => {
                self.focus = (self.focus + LABELS.len() - 1) % LABELS.len();
            }
            KeyCode::Backspace => {
                self.values[self.focus].pop();
                self.port_edited |= self.focus == 1;
            }
            KeyCode::Enter => return self.submit(),
            KeyCode::Char(c) if !held && !c.is_control() => {
                self.values[self.focus].push(c);
                self.port_edited |= self.focus == 1;
            }
            _ => {}
        }
        Step::Stay
    }

    // The first field the types refuse is named, in the order of the form, and given the focus.
    fn submit(&mut self) -> Step {
        let [name, port, private, public] = &self.values;
        let made = AppName::try_from(name.clone())
            .map_err(|why| (0, why))
            .and_then(|app| {
                let port = if self.port_edited {
                    Some(port_of(port).map_err(|why| (1, why))?)
                } else {
                    None
                };
                let private = optional(private).map_err(|why| (2, why))?;
                let public = optional(public).map_err(|why| (3, why))?;
                Ok(Action::AddApp {
                    server: self.server.clone(),
                    app,
                    port,
                    private,
                    public,
                })
            });
        match made {
            Ok(action) => Step::PlanServer(action),
            Err((focus, why)) => {
                self.focus = focus;
                self.error = Some(why);
                Step::Stay
            }
        }
    }
}
