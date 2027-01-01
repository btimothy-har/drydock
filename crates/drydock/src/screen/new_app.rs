//! The form of an address that is to be made: a name and a port, and the switches of its two
//! addresses. It adds an app, and on an app's page a service of it.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drydock_core::paths::{PORT_MAX, PORT_MIN};
use drydock_core::types::{AppName, Hostname, Port, ServerName, ServiceName};

use crate::engine::{Action, free_port};

use super::addresses::{Addresses, Switch};
use super::{Home, Step};

/// The rows under the name's.
pub const LABELS: [&str; 3] = ["Port", "Private", "Public"];
const ROWS: usize = LABELS.len() + 1;
pub const PRIVATE: usize = 2;
pub const PUBLIC: usize = 3;

/// A port that no address of an app of `server` on Home has, nor one of `more`, for a form to
/// start with.
pub fn free_port_on(
    home: &Home,
    server: &ServerName,
    more: impl IntoIterator<Item = Port>,
) -> Option<Port> {
    let apps = (home.servers.iter())
        .filter(|row| row.name == server.as_str())
        .flat_map(|row| &row.apps);
    let taken =
        apps.flat_map(|app| (app.services.iter().map(|service| service.port)).chain([app.port]));
    free_port(server, taken.chain(more))
}

/// What is typed and switched in such a form.
pub struct Fields {
    /// What the name's row is called.
    pub name_label: &'static str,
    /// The two typed fields: the name and the port.
    pub values: [String; 2],
    // Whether a key changed the Port field: an untouched one is only the offer.
    port_edited: bool,
    pub focus: usize,
    /// Why the last Enter was refused, until the next key.
    pub error: Option<String>,
    pub addresses: Addresses,
}

/// The form for an app on a server.
pub struct NewApp {
    pub server: ServerName,
    pub fields: Fields,
}

fn port_of(text: &str) -> Result<Port, String> {
    if text.is_empty() {
        return Err("Give the port the app listens on".to_owned());
    }
    // Text that is no number, or has too many digits for one, is as far from a port as 0 is.
    Port::try_from(text.parse().unwrap_or(0))
        .map_err(|_| format!("Port: a number from {PORT_MIN} to {PORT_MAX}"))
}

impl Fields {
    /// With `port` in the Port field when one is free, and the `tailnet` the Private address is
    /// under when it is known. Private starts on, Public off, and Public offers no domain until
    /// `addresses` hears them.
    pub fn new(name_label: &'static str, port: Option<Port>, tailnet: Option<Hostname>) -> Fields {
        let port = port.map(|port| port.to_string()).unwrap_or_default();
        Fields {
            name_label,
            values: [String::new(), port],
            port_edited: false,
            focus: 0,
            error: None,
            addresses: Addresses::new(tailnet),
        }
    }

    /// A key of the form, `letter` being the one it types. Whether it was Enter, which is for the
    /// form to answer.
    pub fn key(&mut self, code: KeyCode, letter: Option<char>) -> bool {
        self.error = None;
        let typed = self.switch_in_focus().is_none();
        match (code, letter) {
            (KeyCode::Tab | KeyCode::Down, _) => self.focus = (self.focus + 1) % ROWS,
            (KeyCode::BackTab | KeyCode::Up, _) => self.focus = (self.focus + ROWS - 1) % ROWS,
            (KeyCode::Backspace, _) if typed => {
                self.values[self.focus].pop();
                self.port_edited |= self.focus == 1;
            }
            (KeyCode::Enter, _) => return true,
            (_, Some(c)) if typed && !c.is_control() => {
                self.values[self.focus].push(c);
                self.port_edited |= self.focus == 1;
            }
            // A letter with Ctrl or Alt is none.
            (KeyCode::Char(_), None) => {}
            _ => {
                if let Some(switch) = self.switch_in_focus() {
                    self.addresses.key(switch, code);
                }
            }
        }
        false
    }

    /// Says why Enter was refused, with the focus on the field at fault.
    pub fn refuse(&mut self, (focus, why): (usize, String)) {
        self.focus = focus;
        self.error = Some(why);
    }

    /// The port in the field.
    pub fn port(&self) -> Result<Port, (usize, String)> {
        port_of(&self.values[1]).map_err(|why| (1, why))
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
}

impl NewApp {
    /// The form for an app on `server`. An untouched port goes on as none, so the engine chooses
    /// (the held entry's when the app is already in the record).
    pub fn new(server: ServerName, port: Option<Port>, tailnet: Option<Hostname>) -> NewApp {
        NewApp {
            server,
            fields: Fields::new("App name", port, tailnet),
        }
    }

    pub fn key(&mut self, key: &KeyEvent) -> Step {
        let held = key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        let letter = match key.code {
            KeyCode::Char(c) if !held => Some(c),
            _ => None,
        };
        if !self.fields.key(key.code, letter) {
            return Step::Stay;
        }
        match self.submit() {
            Ok(action) => Step::PlanServer(action),
            Err(why) => {
                self.fields.refuse(why);
                Step::Stay
            }
        }
    }

    // The first field the types refuse is named, in the order of the form.
    fn submit(&self) -> Result<Action, (usize, String)> {
        let fields = &self.fields;
        let app = AppName::try_from(fields.values[0].clone()).map_err(|_| {
            let said = "App name: lowercase letters, digits, dashes; a letter first, 21 at most";
            (0, said.to_owned())
        })?;
        let port = (fields.port_edited).then(|| fields.port()).transpose()?;
        let private = (fields.addresses.private)
            .then(|| ServiceName::try_from(app.as_str().to_owned()))
            .transpose()
            .map_err(|why| (PRIVATE, why))?;
        let public = (fields.addresses.host(app.as_str())).map_err(|why| (PUBLIC, why))?;
        Ok(Action::AddApp {
            server: self.server.clone(),
            app,
            port,
            private,
            public,
        })
    }

    /// The name in its addresses: what is typed so far, or a placeholder.
    pub fn name_typed(&self) -> &str {
        match self.fields.values[0].as_str() {
            "" => "<app>",
            name => name,
        }
    }
}
