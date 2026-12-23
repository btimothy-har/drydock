//! Whether each server of Home answers a login, shown in its STATE cell: asked once each time
//! Home is read, off the screen's thread, and only the newest answer of a server is heard.

use drydock_core::types::{Profile, ServerName};

use crate::engine::Installed;
use crate::engine::toolchain::words;
use crate::remote::HeldLists;

use super::{Home, Msg, Screen, ServerLogin, ServerRow};

const CHECKING: &str = "checking …";
const ONLINE: &str = "online";
const OFFLINE: &str = "offline";

impl Screen {
    /// Takes in a Home that was just read: every server says `checking …` until the answer of
    /// its check, which `take_checks` hands out. With no tailnet known there is nothing to log in
    /// to, so those servers are offline.
    pub(super) fn set_home(&mut self, home: Home) {
        self.home = home;
        self.checks.clear();
        for row in &mut self.home.servers {
            row.state = OFFLINE.to_owned();
            let (Some(tailnet), Ok(server)) =
                (&self.home.tailnet, ServerName::try_from(row.name.clone()))
            else {
                continue;
            };
            self.server_checks += 1;
            self.checks.insert(row.name.clone(), self.server_checks);
            self.due.push(ServerLogin {
                read: self.server_checks,
                host: format!("{server}.{tailnet}"),
                server,
                host_key: row.host_key.clone(),
            });
            row.state = CHECKING.to_owned();
        }
    }

    /// The logins to check, once each: the caller answers each with exactly one
    /// `Msg::ServerChecked`.
    pub fn take_checks(&mut self) -> Vec<ServerLogin> {
        std::mem::take(&mut self.due)
    }

    /// The answer of the newest check of a server is heard; any other message goes on.
    pub(super) fn check_on(&mut self, msg: Msg) -> Option<Msg> {
        let Msg::ServerChecked(number, server, read) = msg else {
            return Some(msg);
        };
        if self.checks.get(server.as_str()) == Some(&number)
            && let Some(row) = (self.home.servers.iter_mut()).find(|s| s.name == server.as_str())
        {
            row.state = (if read.is_ok() { ONLINE } else { OFFLINE }).to_owned();
            // What the check read stays with the row: the screen knows a server's lists from it.
            row.toolchain = read.ok();
        }
        None
    }
}

/// What one read of a server found of its toolchain: when it was switched and its lists.
#[derive(Debug, Clone)]
pub struct Toolchain {
    /// `None` when no switch ended well.
    pub installed: Option<Installed>,
    pub lists: HeldLists,
}

impl Toolchain {
    /// The lists a person may act on: a file that is not valid is to be mended first.
    pub(super) fn usable(&self) -> bool {
        !matches!(self.lists, HeldLists::Invalid(_))
    }

    /// The profiles the server was given besides `base` and `private`.
    pub(super) fn held(&self) -> &[Profile] {
        match &self.lists {
            HeldLists::Recorded(lists) | HeldLists::Installed(lists) => &lists.profiles,
            HeldLists::Absent | HeldLists::Invalid(_) => &[],
        }
    }

    /// What the page's `profiles` and `extra packages` rows say.
    pub(super) fn lists_words(&self) -> (String, String) {
        match &self.lists {
            HeldLists::Recorded(lists) | HeldLists::Installed(lists) => (
                profiles_words(&lists.profiles),
                match lists.packages.is_empty() {
                    true => "none".to_owned(),
                    false => words(lists.packages.iter().map(|p| p.as_str())),
                },
            ),
            HeldLists::Absent => ("no toolchain".to_owned(), "no toolchain".to_owned()),
            HeldLists::Invalid(why) => (format!("not valid: {why}"), "not valid".to_owned()),
        }
    }
}

// `base` and `private` come first on every server; the read's lists leave them out.
fn profiles_words(held: &[Profile]) -> String {
    let first = [Profile::Base, Profile::Private];
    words(first.iter().chain(held).map(|p| p.as_str()))
}

impl ServerRow {
    /// The line under the server's row: its profiles once the check read them, nothing before and
    /// when the server is offline.
    pub(super) fn profiles_line(&self) -> String {
        self.toolchain
            .as_ref()
            .map_or_else(String::new, |toolchain| toolchain.lists_words().0)
    }
}
