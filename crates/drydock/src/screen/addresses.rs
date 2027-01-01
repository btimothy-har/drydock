//! An app's two addresses as a person sets them: a switch for each, the public one with a choice of
//! domain, which Cloudflare names once it has answered. The form for a new app and the app's page
//! share it.

use crossterm::event::KeyCode;
use drydock_core::types::{AppName, Hostname, Zone};

use crate::cloudflare::ITEM;

use super::Cloudflare;
use super::draw::{TEXT_WIDTH, chars, clipped};

/// The columns of a row's label, which the drawing pads to.
pub const LABEL_WIDTH: usize = 14;
// What a row's value may fill: the page's text, less the indent and the label's columns.
const VALUE_ROOM: usize = TEXT_WIDTH - 2 - LABEL_WIDTH;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    Private,
    Public,
}

pub struct Addresses {
    /// Whether the app has a Tailscale Service, named after the app.
    pub private: bool,
    tailnet: Option<Hostname>,
    /// What Cloudflare said of the token; none while it is waited for.
    cloudflare: Option<Cloudflare>,
    public: bool,
    /// The domains Public can choose from.
    domains: Vec<Zone>,
    /// The domain Public is on, or comes back on, as an index of `domains`.
    domain: usize,
}

impl Addresses {
    /// Those of a new app: Private on, Public off, which offers no domain until `hears` is told
    /// them. The Private address is under `tailnet` when it is known.
    pub fn new(tailnet: Option<Hostname>) -> Addresses {
        Addresses {
            private: true,
            tailnet,
            cloudflare: None,
            public: false,
            domains: Vec::new(),
            domain: 0,
        }
    }

    /// Those an app has: its public one is on `domain`, which is a choice whatever Cloudflare says.
    pub fn held(private: bool, domain: Option<Zone>, tailnet: Option<Hostname>) -> Addresses {
        Addresses {
            private,
            public: domain.is_some(),
            domains: domain.into_iter().collect(),
            ..Addresses::new(tailnet)
        }
    }

    /// Takes what Cloudflare said of the token. Only the first answer counts, whichever ask it
    /// answers: a later one must not change the choices under a person's hand.
    pub fn hears(&mut self, answer: Cloudflare) {
        if self.cloudflare.is_some() {
            return;
        }
        if let Cloudflare::Domains(named) = &answer {
            // Before the answer there is no domain but the one the app has.
            let held = self.domains.pop();
            self.domains.clone_from(named);
            if let Some(held) = held {
                self.domain = named.iter().position(|d| *d == held).unwrap_or_else(|| {
                    self.domains.insert(0, held);
                    0
                });
            }
        }
        self.cloudflare = Some(answer);
    }

    /// Why Cloudflare named no domains, in full, for the page to draw under the switches.
    pub fn why_no_domains(&self) -> Option<&str> {
        match &self.cloudflare {
            Some(Cloudflare::Unreadable(why) | Cloudflare::Refused(why)) => Some(why),
            _ => None,
        }
    }

    /// The public host they give `app`; none with Public off.
    pub fn host(&self, app: &AppName) -> Result<Option<Hostname>, String> {
        let domain = self.domains.get(self.domain).filter(|_| self.public);
        domain
            .map(|domain| Hostname::try_from(format!("{app}.{domain}")))
            .transpose()
    }

    /// Whether neither is on.
    pub fn none(&self) -> bool {
        !self.private && !self.public
    }

    /// A key on the row of `switch`: Space turns it on and off, and Public has nothing to turn on
    /// without a domain; the arrows pick the next or the previous domain round the ends, while
    /// Public is on.
    pub fn key(&mut self, switch: Switch, code: KeyCode) {
        let count = self.domains.len();
        match (switch, code) {
            (Switch::Private, KeyCode::Char(' ')) => self.private = !self.private,
            (Switch::Public, KeyCode::Char(' ')) if count > 0 => self.public = !self.public,
            (Switch::Public, KeyCode::Left) if self.public => {
                self.domain = (self.domain + count - 1) % count;
            }
            (Switch::Public, KeyCode::Right) if self.public => {
                self.domain = (self.domain + 1) % count;
            }
            _ => {}
        }
    }

    /// Whether the key bar names Space on the row of `switch`, and whether it names the arrows
    /// too: Space where there is something to switch, the arrows where they pick between several
    /// domains.
    pub fn keys_named(&self, switch: Switch) -> (bool, bool) {
        match switch {
            Switch::Private => (true, false),
            Switch::Public => (
                !self.domains.is_empty(),
                self.public && self.domains.len() > 1,
            ),
        }
    }

    // A switch's value: its box, and when it is on the address it makes, cut with `…` so that the
    // value, `tail` included, fits its room.
    fn shown(on: bool, address: &str, tail: &str) -> String {
        if !on {
            return "[ ]  off".to_owned();
        }
        let room = VALUE_ROOM - 5 - chars(tail);
        format!("[x]  {}{tail}", clipped(address, room))
    }

    /// What the Private row of `app` shows.
    pub fn private_shown(&self, app: &str) -> String {
        let address = match &self.tailnet {
            Some(tailnet) => format!("{app}.{tailnet}"),
            None => app.to_owned(),
        };
        Self::shown(self.private, &address, "")
    }

    /// What the Public row of `app` shows: its switch, the choice of domain beside the address
    /// when there is more than one; with no domain to choose from, why not.
    pub fn public_shown(&self, app: &str) -> String {
        let Some(domain) = self.domains.get(self.domain) else {
            let why = match &self.cloudflare {
                None => "asking Cloudflare for the domains …".to_owned(),
                Some(Cloudflare::NotSet) => {
                    "set up Cloudflare: Enter on its row in Cloud".to_owned()
                }
                Some(Cloudflare::Unreadable(_)) => {
                    format!("the item \"{ITEM}\" cannot be used: see Cloud")
                }
                Some(Cloudflare::Refused(_) | Cloudflare::Domains(_)) => {
                    "no domains from Cloudflare".to_owned()
                }
            };
            return format!("[ ]  off  ({why})");
        };
        let count = self.domains.len();
        let tail = if count > 1 {
            format!("   ‹ {} of {count} ›", self.domain + 1)
        } else {
            String::new()
        };
        Self::shown(self.public, &format!("{app}.{domain}"), &tail)
    }
}
