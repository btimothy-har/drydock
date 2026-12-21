//! The two checks that a new machine is up: it appears on the tailnet, and it answers a login,
//! showing its host key.

use std::thread;
use std::time::Instant;

use drydock_core::error::{Error, Result};
use drydock_core::process::RemoteCmd;
use drydock_core::types::{DeployKey, NonEmpty, ServerName};

use super::Engine;
use crate::ssh::Login;
use crate::tailscale::Client;

/// What the wait found on the tailnet.
pub(super) struct Joined {
    pub device: Option<NonEmpty>,
    pub note: Option<String>,
}

impl Engine<'_> {
    /// The client of the operator's Tailscale OAuth client.
    pub(super) fn tailscale(&self) -> Result<Client<'_>> {
        Ok(Client::new(
            self.runner,
            self.item.field("tailscale client id")?,
            self.item.field("tailscale client secret")?,
        ))
    }

    /// A machine of the name with the server `tag` that is on the tailnet before the new one
    /// is made would answer the wait for it (`appear` counts by host name and tag), and the
    /// login would go to that machine: a creation with no state holding a machine is refused.
    ///
    /// A replace is not asked: its state holds the machine, and its apply removes the old
    /// machine's device from the tailnet first, so the new machine joins under the name and the
    /// wait finds it.
    pub(super) fn refuse_a_device_the_tailnet_holds(
        &self,
        name: &ServerName,
        tag: &str,
    ) -> Result<()> {
        if self.tailscale()?.find(name.as_str(), tag)?.is_empty() {
            return Ok(());
        }
        Err(Error::failure(format!(
            "Tailscale already lists a machine named {name} with the tag {tag}, and no state holds the machine it belongs to: the new machine would be taken for it when it joins. Remove {name} in Tailscale's console if nothing uses it, then run this again"
        )))
    }

    /// Asks Tailscale's device list, once each `join_pause`, until it holds a machine of the name
    /// with the server `tag` or the window ends. One is the machine, and its id is kept for a
    /// later removal; more than one (an old machine was left) is a note, and none is kept.
    pub(super) fn appear(&self, name: &ServerName, tag: &str) -> Result<Joined> {
        let client = self.tailscale()?;
        let end = Instant::now() + self.join_window;
        loop {
            let found = client.find(name.as_str(), tag)?;
            match found.as_slice() {
                [] => {}
                [one] => {
                    return Ok(Joined {
                        device: NonEmpty::try_from(one.id.clone()).ok(),
                        note: None,
                    });
                }
                many => {
                    return Ok(Joined {
                        device: None,
                        note: Some(format!(
                            "Tailscale lists {} machines named {name} with the tag {tag}: an old one may be left on the tailnet; look in Tailscale's console",
                            many.len()
                        )),
                    });
                }
            }
            if Instant::now() >= end {
                return Err(Error::failure(format!(
                    "{name} did not join the tailnet in time: look for it in Tailscale's console, then run the same command again"
                )));
            }
            thread::sleep(self.join_pause);
        }
    }

    /// Tries a login over the tailnet until the machine answers or the window ends, and returns
    /// the host key it was trusted by: `pinned` when one is on record, else the first it showed.
    /// A different key than the recorded one is refused at once.
    pub(super) fn wait_for_login(
        &self,
        name: &ServerName,
        host: &str,
        pinned: Option<&DeployKey>,
    ) -> Result<DeployKey> {
        let admin_key = self.item.field("admin key")?;
        let login = Login::start(self.runner, admin_key, host, pinned, self.join_window)?;
        let end = Instant::now() + self.join_window;
        loop {
            let out = login.run(&RemoteCmd::literal("true"))?;
            if out.status == 0 {
                return login.host_key();
            }
            let said = String::from_utf8_lossy(&out.stderr);
            if said.contains("Host key verification failed") {
                return Err(Error::failure(format!(
                    "{host} shows another host key than the one on record: if the server was rebuilt outside drydock, run drydock server destroy {name}, then drydock server new {name}"
                )));
            }
            if Instant::now() >= end {
                let how = if said.contains("Permission denied") {
                    "answered but refused the admin key"
                } else {
                    "did not answer in time"
                };
                return Err(Error::failure(format!(
                    "{host} {how}: look for it in Tailscale's console, then run the same command again"
                )));
            }
            thread::sleep(self.join_pause);
        }
    }
}
