//! What a creation or a destroy asks of Vultr before it starts: whether a server of the name is
//! already there, and whether the region and size a person gave are ones Vultr sells. An update
//! of a server whose state holds no machine meets the creation's refusal too, before anything is
//! done.

use std::collections::BTreeSet;

use drydock_core::error::{Error, Result};
use drydock_core::types::{AppName, ServerName};

use super::{Action, Engine};
use crate::model::ServerFile;
use crate::op::server::login_key_title;
use crate::vendor::Vendors;

impl Engine<'_> {
    // A machine no state holds is one the account may still hold (a creation cut after Vultr made
    // it leaves a state with the tailnet key and no instance): a creation would make a second
    // beside it, and a destroy would forget the row, the one record of it. An update of such a
    // server is refused as a creation is, before anything is done.
    pub(super) fn refuse_a_server_vultr_holds(
        &self,
        name: &ServerName,
        destroy: bool,
        keys: &BTreeSet<AppName>,
    ) -> Result<()> {
        let key = self.item.field("vultr api key")?;
        let held = Vendors::new(self.runner).vultr_servers_labelled(key, name.as_str())?;
        if held.is_empty() {
            return Ok(());
        }
        let ids = held.join(", ");
        Err(Error::failure(if destroy {
            let items: Vec<String> = [format!("\"server {name}\"")]
                .into_iter()
                .chain(
                    keys.iter()
                        .map(|app| format!("\"{}\"", login_key_title(name, app))),
                )
                .collect();
            format!(
                "Vultr holds a server labelled {name} (id {ids}), and no state, in 1Password or in the folder, holds it: nothing was deleted. If it is another vault's and in use, finish this vault's destroy by hand: delete the items {} from vault {} in 1Password, and remove {name} in Tailscale's console only if no machine in use is named so. If nothing uses it, remove it in Vultr, then run this again",
                items.join(", "),
                self.item.vault()
            )
        } else {
            format!(
                "Vultr already holds a server labelled {name} (id {ids}), and no state, in 1Password or in the folder, holds it: it may be another vault's, left by a run, or made by hand. Choose another name, or remove it in Vultr if nothing uses it, then run again"
            )
        }))
    }

    // A region or size a person gave for a new server is one Vultr sells: told here in a sentence,
    // not by OpenTofu failing later. What the settings default to is not asked.
    pub(super) fn refuse_an_id_vultr_lacks(
        &self,
        action: &Action,
        record: &ServerFile,
    ) -> Result<()> {
        let Action::New { region, size, .. } = action else {
            return Ok(());
        };
        let key = self.item.field("vultr api key")?;
        let vendors = Vendors::new(self.runner);
        if let Some(region) = region {
            vendors.vultr_region(key, region.as_str())?;
        }
        if let Some(size) = size {
            vendors.vultr_size(key, record.region.as_str(), size.as_str())?;
        }
        Ok(())
    }
}
