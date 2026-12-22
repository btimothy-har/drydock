//! The two commands on the state that are not part of an apply: removing a retired app's
//! account, home and folder on the volume for good, and recording the hash of what was last
//! pushed to Cloudflare.

use std::fs;
use std::io::{self, Write};

use super::accounts::Accounts;
use super::storage::mounted_source;
use super::{require_root, say};
use drydock_core::error::{Error, Result};
use drydock_core::paths::{APP_USER_PREFIX, Paths};
use drydock_core::process::{Cmd, Program, Runner};
use drydock_core::state::State;
use drydock_core::types::{AppName, CloudflareHash};

/// Deletes the account and home of a retired app, then its folder on the volume; its record and
/// id stay, so the id is never given to another app. Prints nothing for what is already gone. An
/// app the state never recorded (an apply that failed after making its account, before saving
/// the state) has nothing to purge: it is `Ok`, and an account of its name is named and left
/// alone, as the plan leaves an account drydock has no record of. An app recorded and not retired
/// is refused, and so is an account whose id is not the one the state recorded: that is not
/// this app's.
pub fn purge(paths: &Paths, runner: &Runner, app: &AppName, out: &mut dyn Write) -> Result<()> {
    require_root(runner, "purge")?;
    let name = format!("{APP_USER_PREFIX}{app}");
    let recorded = State::load(&paths.state_file())?
        .and_then(|state| state.apps.get(app).map(|a| (a.retired, u32::from(a.uid))));
    let Some((retired, recorded_uid)) = recorded else {
        if Accounts::load(&paths.passwd())?.uid_of(&name).is_some() {
            let line = format!("left alone: {name} is an account drydock has no record of");
            say(out, &line)?;
        }
        return Ok(());
    };
    if !retired {
        return Err(Error::failure(format!("purge: {app} is not a retired app")));
    }
    if let Some(uid) = Accounts::load(&paths.passwd())?.uid_of(&name) {
        if uid != recorded_uid {
            return Err(Error::failure(format!(
                "purge: {name} has uid {uid}, the state recorded {recorded_uid}: it is not deleted"
            )));
        }
        let cmd = Cmd::new(Program::Userdel).arg("-r").arg(&name);
        match runner.run(cmd) {
            Ok(output) if output.status == 0 => say(out, &format!("purge {app}"))?,
            _ => return Err(Error::failure(format!("userdel {name} failed"))),
        }
    }
    delete_folder(paths, runner, app, out)
}

/// Deletes `/data/<app>` and all in it, when `/data` is the mounted volume and the folder is a
/// directory, not a link: a server without a volume has none, and a link is left alone, never
/// followed. Runs after the account is gone, so a rerun of a purge cut short still finds it.
fn delete_folder(paths: &Paths, runner: &Runner, app: &AppName, out: &mut dyn Write) -> Result<()> {
    if mounted_source(paths, runner)?.is_none() {
        return Ok(());
    }
    let path = paths.data_dir().join(app.as_str());
    let failed =
        |e: io::Error| Error::failure(format!("purge: cannot delete {}: {e}", path.display()));
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(failed(e)),
        Ok(meta) if !meta.is_dir() => say(
            out,
            &format!("left alone: {} is not a directory", path.display()),
        ),
        Ok(_) => {
            fs::remove_dir_all(&path).map_err(failed)?;
            say(
                out,
                &format!("deleted {} and all data in it", path.display()),
            )
        }
    }
}

/// `arg` as a Cloudflare hash: 64 lowercase hex digits, with or without `sha256:`.
pub fn parse_hash_arg(arg: &str) -> Result<CloudflareHash> {
    let digest = arg.strip_prefix("sha256:").unwrap_or(arg);
    CloudflareHash::try_from(format!("sha256:{digest}")).map_err(Error::usage)
}

/// Records `hash` as the last push. Prints nothing when it is already recorded.
pub fn set_hash(
    paths: &Paths,
    runner: &Runner,
    hash: &CloudflareHash,
    out: &mut dyn Write,
) -> Result<()> {
    require_root(runner, "set-hash")?;
    let Some(mut state) = State::load(&paths.state_file())? else {
        return Err(Error::failure("set-hash: no state yet; run apply first"));
    };
    if state.cloudflare_hash.as_ref() != Some(hash) {
        say(out, &format!("hash {hash}"))?;
        state.cloudflare_hash = Some(hash.clone());
        state.save(&paths.state_file())?;
    }
    Ok(())
}
