//! The server program's install on a new server, after the check that its login works.

use std::thread;
use std::time::Instant;

use drydock_core::error::{Error, Result};
use drydock_core::process::RemoteCmd;
use drydock_core::types::ServerName;

use super::{Engine, Prepared};
use crate::remote::Remote;
use crate::ssh::Login;

impl Engine<'_> {
    /// Waits for the machine's first-boot setup to end (it installs Nix, which the build needs),
    /// then stages and builds the server program, unless the server holds this tree's build.
    /// The login trusts the host key the check before it recorded.
    pub(super) fn install_server(&self, p: &Prepared, name: &ServerName) -> Result<()> {
        let host = format!("{name}.{}", p.settings.tailnet);
        let admin_key = self.item.field("admin key")?;
        let login = Login::start(
            self.runner,
            admin_key,
            &host,
            p.record.host_key.as_ref(),
            self.app_window,
        )?;
        self.wait_for_setup(&login, &host)?;
        Remote::new(&login).install_if_missing()
    }

    // Asks until cloud-init says it is done, as the wait for the login does: the admin user and
    // sshd come early in the first boot, Nix last.
    fn wait_for_setup(&self, login: &Login, host: &str) -> Result<()> {
        let end = Instant::now() + self.join_window;
        loop {
            let out = login.run(&RemoteCmd::literal("cloud-init status"))?;
            let said = String::from_utf8_lossy(&out.stdout);
            if said.contains("status: done") || said.contains("status: degraded") {
                return Ok(());
            }
            if said.contains("status: error") {
                return Err(Error::failure(format!(
                    "the first setup of {host} ended in an error: read /var/log/cloud-init-output.log on it"
                )));
            }
            if Instant::now() >= end {
                return Err(Error::failure(format!(
                    "the first setup of {host} has not finished: run the same command again"
                )));
            }
            thread::sleep(self.join_pause);
        }
    }
}
