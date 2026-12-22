//! The add-app form: the app's name and port, and a switch for each of its two addresses, the
//! public one with a choice of domain.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drydock_core::paths::{PORT_MAX, PORT_MIN};
use drydock_core::types::{AppName, Hostname, Port, ServerName, ServiceName, Zone};

use crate::engine::{Action, free_port};

use super::draw::{TEXT_WIDTH, chars, clipped};
use super::{Home, Step};

pub const LABELS: [&str; 4] = ["App name", "Port", "Private", "Public"];
pub const PRIVATE: usize = 2;
pub const PUBLIC: usize = 3;

/// The columns of a row's label, which the drawing pads to.
pub const LABEL_WIDTH: usize = 14;
// What a row's value may fill: the page's text, less the indent and the label's columns.
const VALUE_ROOM: usize = TEXT_WIDTH - 2 - LABEL_WIDTH;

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
    tailnet: Option<Hostname>,
    domains: Vec<Zone>,
    public: bool,
    /// The domain Public is on, or comes back on, as an index of `domains`.
    domain: usize,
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
    /// `domains` of the Cloudflare item for Public to choose from, and the `tailnet` the Private
    /// address is under when it is known. Private starts on, Public off.
    pub fn new(
        server: ServerName,
        port: Option<Port>,
        domains: Vec<Zone>,
        tailnet: Option<Hostname>,
    ) -> NewApp {
        let port = port.map(|port| port.to_string()).unwrap_or_default();
        NewApp {
            server,
            values: [String::new(), port],
            port_edited: false,
            focus: 0,
            error: None,
            private: true,
            tailnet,
            domains,
            public: false,
            domain: 0,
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
            KeyCode::Char(' ') if !typed && !held => self.switch(),
            KeyCode::Left | KeyCode::Right if self.public && self.focus == PUBLIC && !held => {
                self.pick_domain(key.code);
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
                    .then(|| Hostname::try_from(format!("{app}.{}", self.domains[self.domain])))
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

    // Whether the focus is on one of the two typed fields, the others being switches.
    fn typing(&self) -> bool {
        self.focus < PRIVATE
    }

    // Space turns the row in focus on and off; Public has nothing to turn on without a domain.
    fn switch(&mut self) {
        if self.focus == PRIVATE {
            self.private = !self.private;
        } else if !self.domains.is_empty() {
            self.public = !self.public;
        }
    }

    // The arrows pick the next or the previous domain round the ends; Public is on, so one is.
    fn pick_domain(&mut self, code: KeyCode) {
        let count = self.domains.len();
        self.domain = if code == KeyCode::Left {
            (self.domain + count - 1) % count
        } else {
            (self.domain + 1) % count
        };
    }

    /// Whether the key bar names Space, and whether it names the arrows too: Space where a switch
    /// is in focus, the arrows where they pick between several domains.
    pub fn keys_named(&self) -> (bool, bool) {
        let switches = match self.focus {
            PRIVATE => true,
            PUBLIC => !self.domains.is_empty(),
            _ => false,
        };
        let picks = self.focus == PUBLIC && self.public && self.domains.len() > 1;
        (switches, picks)
    }

    // What the app is called in an address: what is typed so far, or a placeholder.
    fn app_typed(&self) -> &str {
        if self.values[0].is_empty() {
            "<app>"
        } else {
            &self.values[0]
        }
    }

    // A switch's value: its box, and when it is on the address it makes, cut with `…` so that the
    // value, `tail` included, fits its room.
    fn switch_shown(on: bool, address: &str, tail: &str) -> String {
        if !on {
            return "[ ]  off".to_owned();
        }
        let room = VALUE_ROOM - 5 - chars(tail);
        format!("[x]  {}{tail}", clipped(address, room))
    }

    /// What the Private row shows.
    pub fn private_shown(&self) -> String {
        let app = self.app_typed();
        let address = match &self.tailnet {
            Some(tailnet) => format!("{app}.{tailnet}"),
            None => app.to_owned(),
        };
        Self::switch_shown(self.private, &address, "")
    }

    /// What the Public row shows: its switch, the choice of domain beside the address when there
    /// is more than one; with no domain to choose from, how to get one.
    pub fn public_shown(&self) -> String {
        if self.domains.is_empty() {
            return "[ ]  off  (set up Cloudflare: c on Home)".to_owned();
        }
        let address = format!("{}.{}", self.app_typed(), self.domains[self.domain]);
        let count = self.domains.len();
        let tail = if count > 1 {
            format!("   ‹ {} of {count} ›", self.domain + 1)
        } else {
            String::new()
        };
        Self::switch_shown(self.public, &address, &tail)
    }
}
