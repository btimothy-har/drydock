//! The add-app form: the app's name and port, and the switches of its two addresses.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drydock_core::paths::{PORT_MAX, PORT_MIN};
use drydock_core::types::{AppName, Hostname, Port, ServerName, ServiceName};

use crate::engine::{Action, free_port};

use super::addresses::{Addresses, Switch};
use super::{Home, Step};

pub const LABELS: [&str; 4] = ["App name", "Port", "Private", "Public"];
pub const PRIVATE: usize = 2;
pub const PUBLIC: usize = 3;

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
    /// The two typed fields: the app's name and its port.
    pub values: [String; 2],
    // Whether a key changed the Port field: an untouched one is only the offer, and goes on as no
    // port, so the engine chooses (the held entry's when the app is already in the record).
    port_edited: bool,
    pub focus: usize,
    /// Why the last Enter was refused, until the next key.
    pub error: Option<String>,
    pub addresses: Addresses,
}

fn port_of(text: &str) -> Result<Port, String> {
    if text.is_empty() {
        return Err("Give the port the app listens on".to_owned());
    }
    // Text that is no number, or has too many digits for one, is as far from a port as 0 is.
    Port::try_from(text.parse().unwrap_or(0))
        .map_err(|_| format!("Port: a number from {PORT_MIN} to {PORT_MAX}"))
}

impl NewApp {
    /// The form for an app on `server`, with `port` in the Port field when one is free, and the
    /// `tailnet` the Private address is under when it is known. Private starts on, Public off,
    /// and Public offers no domain until `hears` is told them.
    pub fn new(server: ServerName, port: Option<Port>, tailnet: Option<Hostname>) -> NewApp {
        let port = port.map(|port| port.to_string()).unwrap_or_default();
        NewApp {
            server,
            values: [String::new(), port],
            port_edited: false,
            focus: 0,
            error: None,
            addresses: Addresses::new(tailnet),
        }
    }

    pub fn key(&mut self, key: &KeyEvent) -> Step {
        self.error = None;
        let held = key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        let typed = self.typing();
        match key.code {
            KeyCode::Tab | KeyCode::Down => self.focus = (self.focus + 1) % LABELS.len(),
            KeyCode::BackTab | KeyCode::Up => {
                self.focus = (self.focus + LABELS.len() - 1) % LABELS.len();
            }
            KeyCode::Backspace if typed => {
                self.values[self.focus].pop();
                self.port_edited |= self.focus == 1;
            }
            KeyCode::Enter => return self.submit(),
            KeyCode::Char(c) if typed && !held && !c.is_control() => {
                self.values[self.focus].push(c);
                self.port_edited |= self.focus == 1;
            }
            code => {
                if let Some(switch) = self.switch_in_focus().filter(|_| !held) {
                    self.addresses.key(switch, code);
                }
            }
        }
        Step::Stay
    }

    // The first field the types refuse is named, in the order of the form, and given the focus.
    fn submit(&mut self) -> Step {
        let [name, port] = &self.values;
        let made = AppName::try_from(name.clone())
            .map_err(|_| {
                (
                    0,
                    "App name: lowercase letters, digits, dashes; a letter first, 21 at most"
                        .to_owned(),
                )
            })
            .and_then(|app| {
                let port = if self.port_edited {
                    Some(port_of(port).map_err(|why| (1, why))?)
                } else {
                    None
                };
                let private = (self.addresses.private)
                    .then(|| ServiceName::try_from(app.as_str().to_owned()))
                    .transpose()
                    .map_err(|why| (PRIVATE, why))?;
                let public = (self.addresses.host(&app)).map_err(|why| (PUBLIC, why))?;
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

    // Whether the focus is on one of the two typed fields, the others being switches.
    fn typing(&self) -> bool {
        self.switch_in_focus().is_none()
    }

    fn switch_in_focus(&self) -> Option<Switch> {
        match self.focus {
            PRIVATE => Some(Switch::Private),
            PUBLIC => Some(Switch::Public),
            _ => None,
        }
    }

    /// Whether the key bar names Space, and whether it names the arrows too.
    pub fn keys_named(&self) -> (bool, bool) {
        (self.switch_in_focus()).map_or((false, false), |switch| self.addresses.keys_named(switch))
    }

    // What the app is called in an address: what is typed so far, or a placeholder.
    fn app_typed(&self) -> &str {
        if self.values[0].is_empty() {
            "<app>"
        } else {
            &self.values[0]
        }
    }

    /// What the Private row shows.
    pub fn private_shown(&self) -> String {
        self.addresses.private_shown(self.app_typed())
    }

    /// What the Public row shows.
    pub fn public_shown(&self) -> String {
        self.addresses.public_shown(self.app_typed())
    }
}
