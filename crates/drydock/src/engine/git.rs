//! The git name and email of the profile `identity`. They are read from the settings git uses
//! outside a repository on the Mac drydock runs on (the system's, `~/.gitconfig` and
//! `~/.config/git/config`), and set in the plain `~/.gitconfig` of the account whose toolchain is
//! switched, a file no switch writes, so they are never in the Nix store and no switch removes
//! them. Every other setting of that file stays, such as the 1Password app's commit signing.

use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use drydock_core::error::{Error, Result};
use drydock_core::files::{remove_optional, write_atomic};
use drydock_core::process::{Cmd, Program, Runner};
use drydock_core::types::{Email, PersonName, Profile};

use super::Engine;
use super::plan::{Account, GIT, Step, Verb};
use super::toolchain::row;
use crate::remote::{Remote, said_failed};

const UNSET: &str = r#"the profile identity takes the name and email of git on this Mac, and git has none: run git config --global user.name "<your name>" and git config --global user.email <your email>, then run again"#;

impl Engine<'_> {
    /// Where git edits a copy of a `~/.gitconfig`: drydock's own folder, under its lock.
    pub(super) fn git_scratch(&self) -> PathBuf {
        self.workdir.root().join("gitconfig.edit")
    }
}

pub(super) struct GitIdentity {
    name: PersonName,
    email: Email,
}

// One of git's settings, `None` when it is not set or empty. A read with `--global` sees only
// `~/.gitconfig` once that file is there, missing what Home Manager writes in
// `~/.config/git/config`; this reads every file a commit would, but the settings of the
// repository drydock may be started in.
fn setting(runner: &Runner, key: &str) -> Result<Option<String>> {
    let read = ["--git-dir=/nonexistent", "config", key];
    let out = runner.run(Cmd::new(Program::Git).args(read))?;
    match out.status {
        0 => Ok(
            Some(String::from_utf8_lossy(&out.stdout).trim_end().to_owned())
                .filter(|value| !value.is_empty()),
        ),
        1 => Ok(None),
        status => Err(said_failed("git could not read its settings", status, &out)),
    }
}

/// `Name <email>` when git has both settings, else `None`.
pub(super) fn name_and_email(runner: &Runner) -> Result<Option<String>> {
    Ok(setting(runner, "user.name")?
        .zip(setting(runner, "user.email")?)
        .map(|(name, email)| format!("{name} <{email}>")))
}

impl GitIdentity {
    /// With `identity` among `profiles`, the name and email git has on this Mac; refused when git
    /// has none.
    pub(super) fn of(runner: &Runner, profiles: &[Profile]) -> Result<Option<GitIdentity>> {
        if !profiles.contains(&Profile::Identity) {
            return Ok(None);
        }
        let (Some(name), Some(email)) = (
            setting(runner, "user.name")?,
            setting(runner, "user.email")?,
        ) else {
            return Err(Error::failure(UNSET));
        };
        let refuse = |why: String| {
            Error::failure(format!(
                "git's {why}: correct it with git config --global, then run again"
            ))
        };
        Ok(Some(GitIdentity {
            name: PersonName::try_from(name).map_err(refuse)?,
            email: Email::try_from(email).map_err(refuse)?,
        }))
    }

    /// The row that records them on the machine `account` names.
    pub(super) fn row(&self, account: Account) -> Step {
        row(
            account,
            Verb::Record,
            format!("{GIT}{} <{}>", self.name, self.email),
        )
    }

    // `config` with the name and email set and every other setting kept: git edits a copy at
    // `scratch`, which is gone after, as is a copy or lock a run cut short left there.
    fn set_in(&self, runner: &Runner, config: &[u8], scratch: &Path) -> Result<Vec<u8>> {
        let lock = scratch.with_extension("edit.lock");
        remove_optional(&lock)?;
        write_atomic(scratch, config, 0o600, 0o700)?;
        let set = self.edit(runner, scratch);
        remove_optional(scratch)?;
        set
    }

    fn edit(&self, runner: &Runner, scratch: &Path) -> Result<Vec<u8>> {
        let pairs = [
            ("user.name", self.name.as_str()),
            ("user.email", self.email.as_str()),
        ];
        for (key, value) in pairs {
            let set = Cmd::new(Program::Git)
                .args(["config", "--file"])
                .arg(scratch)
                .args(["--replace-all", key, value]);
            let out = runner.run(set)?;
            if out.status != 0 {
                return Err(said_failed(
                    "git could not set its name and email",
                    out.status,
                    &out,
                ));
            }
        }
        fs::read(scratch)
            .map_err(|e| Error::failure(format!("cannot read {}: {e}", scratch.display())))
    }

    /// Sets them in `home`'s `~/.gitconfig` on this Mac, written only when it changes. A link
    /// there, such as one an earlier Home Manager generation made into the Nix store, is always
    /// made a plain file, since the switch after may remove it; its target is left as it is.
    pub(super) fn set_on_mac(&self, runner: &Runner, home: &Path, scratch: &Path) -> Result<()> {
        let path = home.join(".gitconfig");
        let config = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::NotFound => Vec::new(),
            Err(e) => {
                return Err(Error::failure(format!(
                    "cannot read {}: {e}",
                    path.display()
                )));
            }
        };
        let set = self.set_in(runner, &config, scratch)?;
        let link = fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink());
        if set == config && !link {
            return Ok(());
        }
        let mode = match fs::metadata(&path) {
            Ok(m) if !link => m.permissions().mode() & 0o777,
            _ => 0o644,
        };
        write_atomic(&path, &set, mode, 0o755)
    }

    /// Sets them in the `~/.gitconfig` of the account `remote` logs in to, written only when it
    /// changes. Only the Mac's git edits it, so a server needs no git of its own.
    pub(super) fn set_on_server(
        &self,
        runner: &Runner,
        remote: &Remote,
        scratch: &Path,
    ) -> Result<()> {
        let config = remote.gitconfig()?;
        let set = self.set_in(runner, &config, scratch)?;
        if set == config {
            return Ok(());
        }
        remote.put_gitconfig(set)
    }
}
