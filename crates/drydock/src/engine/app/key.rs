//! The login key pair of an app: one ed25519 pair, kept in one item of drydock's vault that
//! drydock tags as its own, so that destroying the server finds and deletes it. The public half
//! is the item's field `public key`, and what the record's entry holds. The private half is
//! the item's one attachment, which is the only way the op client takes a value that is in no
//! argument of the `op` call.

use std::fmt::Display;
use std::fs;

use drydock_core::error::{Error, Result};
use drydock_core::paths::APP_USER_PREFIX;
use drydock_core::process::{Cmd, Program, Runner, Secret};
use drydock_core::types::DeployKey;

use super::Job;
use crate::engine::Engine;
use crate::op::Item;
use crate::op::items::Assign;
use crate::op::server::login_key_title;
use crate::private::PrivateDir;

const SECTION: &str = "login key";
const PUBLIC_KEY: &str = "public key";

impl Engine<'_> {
    // The public half of the app's login key: the one its item holds, else that of a pair made
    // now and put in the item. The item is read by its title before anything is made, for `op`
    // makes a second item of one title and a rerun after a lost answer must find the first.
    pub(super) fn login_key(&self, job: &Job) -> Result<DeployKey> {
        let op = self.op_for_apps()?;
        let title = login_key_title(job.server, job.app);
        if let Some(item) = op.item(title.as_str())? {
            refuse_foreign(&item, &title)?;
            return item
                .field(PUBLIC_KEY)
                .and_then(Secret::deploy_key)
                .map_err(|_| {
                    Error::failure(format!(
                        "the item \"{title}\" holds no public key: delete it in 1Password, then run this again"
                    ))
                });
        }
        let comment = format!("{APP_USER_PREFIX}{}", job.app);
        let (private, public) = generate(self.runner, &comment)?;
        let key = public.deploy_key()?;
        let assigns = [Assign::Text {
            section: SECTION,
            label: PUBLIC_KEY,
            value: key.as_str(),
        }];
        op.create_own_item("Secure Note", title.as_str(), &assigns, Some(&private))?;
        Ok(key)
    }
}

// An item of the key's title that the owner made is neither used nor deleted: drydock's purge
// deletes only the items it tagged, so the app's key would outlive its removal.
pub(super) fn refuse_foreign(item: &Item, title: &impl Display) -> Result<()> {
    if item.is_own() {
        return Ok(());
    }
    Err(Error::failure(format!(
        "the item \"{title}\" in 1Password is not drydock's: rename or delete it, then run this again"
    )))
}

// A new pair, the private half first. `ssh-keygen` writes files, so they are made in a folder
// only the owner can enter, which is gone when this returns.
fn generate(runner: &Runner, comment: &str) -> Result<(Secret, Secret)> {
    let dir = PrivateDir::new("drydock-login-key")?;
    dir.remove_stale();
    let path = dir.path("key");
    let made = runner.run(
        Cmd::new(Program::SshKeygen)
            .args(["-q", "-t", "ed25519", "-N", "", "-C", comment, "-f"])
            .arg(&path),
    )?;
    if made.status != 0 {
        return Err(Error::failure(format!(
            "ssh-keygen exited with status {}",
            made.status
        )));
    }
    let unreadable = |_| Error::failure("ssh-keygen made no key");
    let private = fs::read_to_string(&path).map_err(unreadable)?;
    let public = fs::read_to_string(path.with_extension("pub")).map_err(unreadable)?;
    Ok((
        Secret::text(private)?,
        Secret::text(public.trim_end().to_owned())?,
    ))
}
