//! The server program's install on a new server, after the check that its login works.

use drydock_core::error::Result;
use drydock_core::types::ServerName;

use super::{Engine, Prepared};
use crate::remote::Remote;
use crate::ssh::Login;

impl Engine<'_> {
    /// Stages and builds the server program, unless the server holds this tree's build. The
    /// login trusts the host key the check before it recorded.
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
        Remote::new(&login).install_if_missing()
    }
}
