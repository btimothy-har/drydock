//! The add-app form: the app's name and port, a switch for its private name, and a choice of the
//! public domain.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drydock_core::paths::{PORT_MAX, PORT_MIN};
use drydock_core::types::{AppName, Hostname, Port, ServerName, ServiceName, Zone};

use crate::engine::{Action, free_port};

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
    /// Whether the app has a Tailscale Service, named after the app.
    private: bool,
    domains: Vec<Zone>,
    /// What Public is on: 0 is off, `n` is the `n`th of `domains`.
    public: usize,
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
    /// `domains` of the Cloudflare item for Public to choose from. Private starts on, Public off.
    pub fn new(server: ServerName, port: Option<Port>, domains: Vec<Zone>) -> NewApp {
        let port = port.map(|port| port.to_string()).unwrap_or_default();
        NewApp {
            server,
            values: [String::new(), port],
            port_edited: false,
            focus: 0,
            error: None,
            private: true,
            domains,
            public: 0,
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
            KeyCode::Char(' ') | KeyCode::Left | KeyCode::Right if !typed && !held => {
                self.choose(key.code);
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
            _ => {}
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
                let private = self
                    .private
                    .then(|| ServiceName::try_from(app.as_str().to_owned()))
                    .transpose()
                    .map_err(|why| (PRIVATE, why))?;
                let public = self
                    .public
                    .checked_sub(1)
                    .map(|chosen| Hostname::try_from(format!("{app}.{}", self.domains[chosen])))
                    .transpose()
                    .map_err(|why| (PUBLIC, why))?;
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

    /// Whether the focus is on one of the two typed fields, the others being switches.
    pub fn typing(&self) -> bool {
        self.focus < PRIVATE
    }

    // Space and the arrows move the switch and the choice; the typed fields do not hear them.
    fn choose(&mut self, code: KeyCode) {
        if self.focus == PRIVATE {
            self.private = !self.private;
        } else if !self.domains.is_empty() {
            let choices = self.domains.len() + 1;
            self.public = if code == KeyCode::Left {
                (self.public + choices - 1) % choices
            } else {
                (self.public + 1) % choices
            };
        }
    }

    /// What the Private row shows.
    pub fn private_shown(&self) -> String {
        let mark = if self.private { "[x]" } else { "[ ]" };
        if self.focus == PRIVATE {
            format!("{mark}  (Space switches)")
        } else {
            mark.to_owned()
        }
    }

    /// What the Public row shows: off or `<app>.<domain>`, the app being what is typed so far;
    /// with no domain to choose from, how to get one.
    pub fn public_shown(&self) -> String {
        if self.domains.is_empty() {
            return "off  (set up Cloudflare: c on Home)".to_owned();
        }
        let app = if self.values[0].is_empty() {
            "<app>"
        } else {
            &self.values[0]
        };
        let chosen = match self.public.checked_sub(1) {
            Some(chosen) => format!("{app}.{}", self.domains[chosen]),
            None => "off".to_owned(),
        };
        if self.focus == PUBLIC {
            format!("{chosen}  (Space chooses)")
        } else {
            chosen
        }
    }
}
