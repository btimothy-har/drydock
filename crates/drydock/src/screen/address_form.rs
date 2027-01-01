//! The addresses of an app as its page sets them: the app's own and each of its services, with a
//! switch for private and one for public. `n` adds a service, `x` marks one to be removed, and Enter
//! makes one change of it all.

use std::collections::BTreeMap;

use crossterm::event::KeyCode;
use drydock_core::types::{
    AppName, Hostname, Port, ServerName, ServiceLabel, Zone, name_of_service,
};

use crate::engine::{Action, At, ServiceAt};

use super::addresses::{Addresses, LABEL_WIDTH, Switch};
use super::draw::windowed_to;
use super::draw_plan_run::indented;
use super::draw_server::{address_form_bar, address_form_rows};
use super::new_app::{Fields, PRIVATE, free_port_on};
use super::scroll::BODY;
use super::{AppRow, Cloudflare, Home};

const SWITCHES: [(Switch, &str); 2] = [(Switch::Private, "Private"), (Switch::Public, "Public")];
// The fewest rows that show an address whole and how many more there are.
const LEAST_ROOM: usize = 4;

/// What a key of the page comes to.
pub(super) enum Pressed {
    Stay,
    Back,
    Review(Action),
}

// Where an address is, for a change to be told from what was there.
type Place = (bool, Option<Hostname>);

/// One address of the app: its own, or that of a service.
struct Entry {
    service: Option<ServiceLabel>,
    /// The name in both addresses.
    name: String,
    port: Port,
    addresses: Addresses,
    /// Where the record has it; none for a service added here.
    held: Option<Place>,
    /// It is to be removed.
    going: bool,
}

pub(super) struct AddressForm {
    server: ServerName,
    app: AppName,
    tailnet: Option<Hostname>,
    cloudflare: Option<Cloudflare>,
    entries: Vec<Entry>,
    /// The entry with the mark, and the switch of it.
    at: (usize, usize),
    /// The service being added.
    adding: Option<Fields>,
    /// Why the last key was refused, until the next.
    error: Option<String>,
}

impl Entry {
    fn called(&self) -> &str {
        match &self.service {
            None => &self.name,
            Some(service) => service.as_str(),
        }
    }

    fn place(&self) -> Result<Place, String> {
        Ok((self.addresses.private, self.addresses.host(&self.name)?))
    }
}

impl AddressForm {
    pub(super) fn new(
        server: ServerName,
        app: AppName,
        row: &AppRow,
        tailnet: Option<Hostname>,
    ) -> AddressForm {
        let entry =
            |service: Option<&ServiceLabel>, port, private: bool, public: Option<&String>| {
                let name = match service {
                    None => app.to_string(),
                    Some(service) => format!("{app}-{service}"),
                };
                let domain = public
                    .and_then(|host| host.strip_prefix(&format!("{name}.")))
                    .and_then(|domain| Zone::try_from(domain.to_owned()).ok());
                let host = public.and_then(|host| Hostname::try_from(host.clone()).ok());
                Entry {
                    service: service.cloned(),
                    name,
                    port,
                    addresses: Addresses::held(private, domain, tailnet.clone()),
                    held: Some((private, host)),
                    going: false,
                }
            };
        let own = entry(None, row.port, row.private.is_some(), row.public.as_ref());
        let services = (row.services.iter()).map(|it| {
            entry(
                Some(&it.name),
                it.port,
                it.private.is_some(),
                it.public.as_ref(),
            )
        });
        let entries = std::iter::once(own).chain(services).collect();
        AddressForm {
            entries,
            server,
            app,
            tailnet,
            cloudflare: None,
            at: (0, 0),
            adding: None,
            error: None,
        }
    }

    /// Why there is no plan for the change that was asked for.
    pub(super) fn refused(&mut self, why: String) {
        self.error = Some(why);
    }

    pub(super) fn hears(&mut self, answer: &Cloudflare) {
        let all = (self.entries.iter_mut().map(|entry| &mut entry.addresses))
            .chain(self.adding.as_mut().map(|form| &mut form.addresses));
        for addresses in all {
            addresses.hears(answer.clone());
        }
        self.cloudflare.get_or_insert_with(|| answer.clone());
    }

    pub(super) fn key(&mut self, code: KeyCode, letter: Option<char>, home: &Home) -> Pressed {
        self.error = None;
        if let Some(form) = &mut self.adding {
            if code == KeyCode::Esc {
                self.adding = None;
            } else if form.key(code, letter) {
                self.add();
            }
            return Pressed::Stay;
        }
        let (at, switch) = self.at;
        let rows = self.entries.len() * SWITCHES.len();
        let to = |row: usize| (row / SWITCHES.len(), row % SWITCHES.len());
        let row = at * SWITCHES.len() + switch;
        match (code, letter) {
            (KeyCode::Esc, _) => return Pressed::Back,
            (KeyCode::Tab | KeyCode::Down, _) => self.at = to((row + 1) % rows),
            (KeyCode::BackTab | KeyCode::Up, _) => self.at = to((row + rows - 1) % rows),
            (_, Some('n')) => self.open_new(home),
            (_, Some('x')) => self.mark_going(),
            (KeyCode::Enter, _) => match self.change() {
                Ok(action) => return Pressed::Review(action),
                Err(why) => self.error = Some(why),
            },
            _ if self.entries[at].going => {}
            (code, _) => self.entries[at].addresses.key(SWITCHES[switch].0, code),
        }
        Pressed::Stay
    }

    fn open_new(&mut self, home: &Home) {
        let here = self.entries.iter().map(|entry| entry.port);
        let port = free_port_on(home, &self.server, here);
        let mut form = Fields::new("Service name", port, self.tailnet.clone());
        if let Some(answer) = &self.cloudflare {
            form.addresses.hears(answer.clone());
        }
        self.adding = Some(form);
    }

    // The service of the form joins the others, with the mark on it.
    fn add(&mut self) {
        let Some(mut form) = self.adding.take() else {
            return;
        };
        match self.entry_of(&form) {
            Ok((service, name, port)) => {
                self.entries.push(Entry {
                    service: Some(service),
                    name,
                    port,
                    addresses: form.addresses,
                    held: None,
                    going: false,
                });
                self.at = (self.entries.len() - 1, 0);
            }
            Err(why) => {
                form.refuse(why);
                self.adding = Some(form);
            }
        }
    }

    fn entry_of(&self, form: &Fields) -> Result<(ServiceLabel, String, Port), (usize, String)> {
        let service = ServiceLabel::try_from(form.values[0].clone()).map_err(|_| {
            let said =
                "Service name: lowercase letters, digits, dashes; a letter first, no dash last";
            (0, said.to_owned())
        })?;
        let name = name_of_service(&self.app, &service).map_err(|why| (0, why))?;
        if (self.entries.iter()).any(|entry| entry.service.as_ref() == Some(&service)) {
            return Err((
                0,
                format!(
                    "{} has a service {service} already. To give it another port, remove it with x and Enter first, then add it again.",
                    self.app
                ),
            ));
        }
        let port = form.port()?;
        if form.addresses.none() {
            return Err((
                PRIVATE,
                format!("{service} needs an address: turn Private or Public on."),
            ));
        }
        (form.addresses.host(name.as_str())).map_err(|why| (0, why))?;
        Ok((service, name.to_string(), port))
    }

    // A service the record has is marked, and again is not; one added here is dropped.
    fn mark_going(&mut self) {
        let at = self.at.0;
        let entry = &mut self.entries[at];
        if entry.service.is_none() {
            self.error = Some(format!(
                "x removes a service. To take {} off {}, go back and press x.",
                self.app, self.server
            ));
        } else if entry.held.is_some() {
            entry.going = !entry.going;
        } else {
            self.entries.remove(at);
            self.at = (at - 1, 0);
        }
    }

    // The change Enter asks for: what differs from the record. With nothing changed it is every
    // address as it is, which ends a change that was cut off.
    fn change(&self) -> Result<Action, String> {
        let staying = || self.entries.iter().filter(|entry| !entry.going);
        if let Some(entry) = staying().find(|entry| entry.addresses.none()) {
            return Err(match &entry.service {
                None => format!(
                    "{0} needs an address: turn Private or Public on. To take {0} off {1}, go back and press x.",
                    self.app, self.server
                ),
                Some(service) => format!(
                    "{service} needs an address: turn Private or Public on, or press x to remove it."
                ),
            });
        }
        let mut wanted = Vec::new();
        for entry in &self.entries {
            let place = (!entry.going).then(|| entry.place()).transpose()?;
            wanted.push((entry, place));
        }
        let changed = |(entry, place): &(&Entry, Option<Place>)| entry.held != *place;
        let all = !wanted.iter().any(changed);
        let (mut own, mut services) = (None, BTreeMap::new());
        for (entry, place) in wanted.into_iter().filter(|it| all || changed(it)) {
            let at = place.map(|(private, public)| At { private, public });
            match &entry.service {
                None => own = at,
                Some(service) => {
                    let port = Some(entry.port);
                    services.insert(service.clone(), at.map(|at| ServiceAt { port, at }));
                }
            }
        }
        Ok(Action::SwitchApp {
            server: self.server.clone(),
            app: self.app.clone(),
            own,
            services,
        })
    }

    pub(super) fn rows(&self) -> Vec<String> {
        if let Some(form) = &self.adding {
            let typed = match form.values[0].as_str() {
                "" => "<service>",
                name => name,
            };
            let mut rows = indented(&format!("A service of {} on {}:", self.app, self.server));
            rows.push(String::new());
            rows.extend(address_form_rows(form, &format!("{}-{typed}", self.app)));
            rows.push(String::new());
            rows.extend(indented(
                "Each service has its own address. Services of one app may have the same port.",
            ));
            return rows;
        }
        let mut rows = indented(&format!(
            "The addresses of {} on {}:",
            self.app, self.server
        ));
        rows.push(String::new());
        let after = self.rows_after();
        let mut listed = Vec::new();
        let mut last = None;
        for (i, entry) in self.entries.iter().enumerate() {
            if i > 0 {
                listed.push(String::new());
            }
            let going = if entry.going { "   to be removed" } else { "" };
            listed.push(format!(
                "  {:<13} port {}{going}",
                entry.called(),
                entry.port
            ));
            for (j, (switch, label)) in SWITCHES.iter().enumerate() {
                let shown = match switch {
                    Switch::Private => entry.addresses.private_shown(&entry.name),
                    Switch::Public => entry.addresses.public_shown(&entry.name),
                };
                let mark = if self.at == (i, j) { ">" } else { " " };
                listed.push(format!("{mark} {label:<LABEL_WIDTH$}{shown}"));
            }
            if i == self.at.0 {
                last = Some(listed.len() - 1);
            }
        }
        // The list moves with the mark; what is above and under it stays in view.
        let room = BODY
            .saturating_sub(rows.len() + after.len())
            .max(LEAST_ROOM);
        rows.extend(windowed_to(listed, room, last));
        rows.extend(after);
        rows
    }

    // What follows the list: the line for the compose file, of the address with the mark, then
    // why something is not as asked, or what the switches mean.
    fn rows_after(&self) -> Vec<String> {
        let entry = &self.entries[self.at.0];
        let mut rows = vec![String::new()];
        rows.extend(indented(&format!(
            "In the compose file: 127.0.0.1:{}:<port in the container>",
            entry.port
        )));
        let why = (self.error.as_deref().into_iter()).chain(entry.addresses.why_no_domains());
        let why: Vec<&str> = why.collect();
        if why.is_empty() {
            rows.extend(indented("Private is for the devices your tailnet's policy lets in. Public is for anyone on the Internet: drydock puts no login in front of it."));
            rows.push(String::new());
            rows.extend(indented(&format!(
                "{} keeps running, with its data, login key and secrets.",
                self.app
            )));
        }
        for said in why {
            rows.push(String::new());
            rows.extend(indented(said));
        }
        rows
    }

    pub(super) fn bar(&self) -> String {
        if let Some(form) = &self.adding {
            return address_form_bar(form, "add");
        }
        let entry = &self.entries[self.at.0];
        let (space, arrows) = match entry.going {
            true => (false, false),
            false => entry.addresses.keys_named(SWITCHES[self.at.1].0),
        };
        let keys = [
            ("Tab next", true),
            ("Space on/off", space),
            ("←/→ domain", arrows),
            ("n new", true),
            ("x remove", entry.service.is_some() && !entry.going),
            ("x keep", entry.going),
            ("Enter review", true),
            ("Esc back", true),
        ];
        // Two spaces between them: all at once would be too wide with three.
        let named: Vec<&str> = keys
            .iter()
            .filter(|(_, on)| *on)
            .map(|(key, _)| *key)
            .collect();
        named.join("  ")
    }
}
