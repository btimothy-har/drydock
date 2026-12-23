//! Whether each server of Home answers a login, shown in its STATE cell: asked once each time
//! Home is read, off the screen's thread, and only the newest answer of a server is heard.

use drydock_core::types::ServerName;

use super::{Home, Msg, Screen, ServerLogin};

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
            // What the check read stays with the row: the screen learns the toolchain here.
            row.installed = read.ok();
        }
        None
    }
}
