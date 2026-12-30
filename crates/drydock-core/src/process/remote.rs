//! The text `ssh` runs on the server, and the fixed commands the Mac sends.

use crate::paths::{build_script, exit_lock_busy, fetch_script, locked, stage_script};
use crate::request::RequestStorage;
use crate::types::{
    AppName, CloudflareHash, CommitSha, DiskSerial, ReleaseVersion, ServerRelease, Sha256,
    TailscaleVersion, VolumeName,
};

mod sealed {
    pub trait Sealed {}
}

/// A value that may be put in a remote command. Sealed: only the types that cannot hold a
/// quote, a space or a newline implement it.
pub trait RemoteArg: sealed::Sealed {
    fn as_arg(&self) -> &str;
}

// Each type cannot hold a quote, a space or a newline, whatever it was built from.
macro_rules! remote_args {
    ($($t:ty),*) => {$(
        impl sealed::Sealed for $t {}

        impl RemoteArg for $t {
            fn as_arg(&self) -> &str {
                self.as_str()
            }
        }
    )*};
}

remote_args!(
    CommitSha,
    AppName,
    CloudflareHash,
    DiskSerial,
    ReleaseVersion,
    Sha256,
    TailscaleVersion,
    VolumeName
);

/// The text `ssh` runs on the server: fixed text and `RemoteArg`s only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteCmd(String);

impl RemoteCmd {
    pub fn literal(text: &'static str) -> RemoteCmd {
        RemoteCmd(text.to_owned())
    }

    /// Appends a space and the argument. A `&str` or `String` is refused at compile time:
    ///
    /// ```compile_fail,E0277
    /// use drydock_core::process::RemoteCmd;
    /// let _ = RemoteCmd::literal("echo").arg(&"text");
    /// ```
    pub fn arg(mut self, a: &impl RemoteArg) -> RemoteCmd {
        self.0.push(' ');
        self.0.push_str(a.as_arg());
        self
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The remote text that, under the server's lock, replaces the stage with the tree of the commit
/// unless the stage already holds a build of it; `STAGE_SCRIPT` has no single quote, so it
/// survives the remote shell's quoting unchanged. Exits `EXIT_LOCK_BUSY` at once when another run
/// holds the lock.
pub fn stage_cmd(commit: &CommitSha) -> RemoteCmd {
    RemoteCmd::literal(locked!("sh -c '", stage_script!(), "' sh")).arg(commit)
}

/// The remote text that, under the server's lock, builds the staged tree unless a build is there;
/// exits `EXIT_LOCK_BUSY` at once when another run holds the lock.
pub fn build_cmd() -> RemoteCmd {
    RemoteCmd::literal(locked!("sh -c '", build_script!(), "'"))
}

/// The remote text that, under the server's lock, downloads the release's server program for the
/// server's CPU, checks it against the hash this program was released with and puts it in the
/// Nix store, unless the stage holds a build; exits `EXIT_LOCK_BUSY` at once when another run
/// holds the lock.
pub fn fetch_cmd(release: &ServerRelease) -> RemoteCmd {
    RemoteCmd::literal(locked!("sh -c '", fetch_script!(), "' sh"))
        .arg(&release.version)
        .arg(&release.sha256_x86_64)
        .arg(&release.sha256_aarch64)
}

pub fn plan_cmd() -> RemoteCmd {
    RemoteCmd::literal(
        "sudo /var/lib/drydock/stage/result/bin/drydock-server plan --stage /var/lib/drydock/stage",
    )
}

/// The remote text that, under the server's lock, applies the staged program's plan; exits
/// `EXIT_LOCK_BUSY` at once when another run holds the lock.
pub fn apply_cmd() -> RemoteCmd {
    RemoteCmd::literal(locked!(
        "/var/lib/drydock/stage/result/bin/drydock-server apply --stage /var/lib/drydock/stage"
    ))
}

/// The remote text that, under the server's lock, stops the app sessions and unmounts the
/// volume; exits `EXIT_LOCK_BUSY` at once when another run holds the lock.
pub fn storage_release_cmd() -> RemoteCmd {
    RemoteCmd::literal(locked!(
        "/var/lib/drydock/stage/result/bin/drydock-server storage-release"
    ))
}

/// The remote text that prints what the server says of itself as a machine; it takes no lock, so it
/// answers while an update is under way.
pub fn system_status_cmd() -> RemoteCmd {
    RemoteCmd::literal("sudo /var/lib/drydock/stage/result/bin/drydock-server system status")
}

/// The remote text that lists what an update of Ubuntu's packages would change, and changes
/// nothing.
pub fn system_packages_cmd() -> RemoteCmd {
    RemoteCmd::literal("sudo /var/lib/drydock/stage/result/bin/drydock-server system packages")
}

/// The remote text that, under the server's lock, has the server update Ubuntu's packages and
/// move Tailscale to `to` by itself; exits `EXIT_LOCK_BUSY` at once when another run holds the lock.
pub fn system_start_cmd(to: &TailscaleVersion) -> RemoteCmd {
    RemoteCmd::literal(locked!(
        "/var/lib/drydock/stage/result/bin/drydock-server system start"
    ))
    .arg(to)
}

/// The remote text that says somebody logged in while Tailscale `running` runs. The update that
/// waits for this word holds the server's lock, so this takes none.
pub fn system_keep_cmd(running: &TailscaleVersion) -> RemoteCmd {
    RemoteCmd::literal("sudo /var/lib/drydock/stage/result/bin/drydock-server system keep")
        .arg(running)
}

/// The remote text that, under the server's lock, has the server move `/data` from one volume to
/// the other by itself; exits `EXIT_LOCK_BUSY` at once when another run holds the lock, as the move
/// does while the apps are down.
pub fn move_start_cmd(from: &RequestStorage, to: &RequestStorage) -> RemoteCmd {
    RemoteCmd::literal(locked!(
        "/var/lib/drydock/stage/result/bin/drydock-server move start"
    ))
    .arg(&from.volume)
    .arg(&from.serial)
    .arg(&to.volume)
    .arg(&to.serial)
}

/// The remote text that prints where the move of `/data` stands; it takes no lock, so it answers
/// while one is under way.
pub fn move_status_cmd() -> RemoteCmd {
    RemoteCmd::literal("sudo /var/lib/drydock/stage/result/bin/drydock-server move status")
}

/// The remote text that, under the server's lock, restarts the machine; exits `EXIT_LOCK_BUSY` at
/// once when another run holds the lock.
pub fn restart_cmd() -> RemoteCmd {
    RemoteCmd::literal(locked!("systemctl reboot"))
}

/// The remote text that prints the id of the machine's running boot, another one after each start.
pub fn boot_id_cmd() -> RemoteCmd {
    RemoteCmd::literal("cat /proc/sys/kernel/random/boot_id")
}

/// The remote text that prints the name the stage was made with, when the stage's build is
/// there: what tells the Mac the server already holds the code it would stage.
pub fn probe_cmd() -> RemoteCmd {
    RemoteCmd::literal(
        "sudo sh -c 'test -x /var/lib/drydock/stage/result/bin/drydock-server && cat /var/lib/drydock/stage/COMMIT'",
    )
}

/// The remote text that prints the server's state file, or nothing before the first apply.
pub fn state_cmd() -> RemoteCmd {
    RemoteCmd::literal(
        "sudo sh -c 'if test -e /var/lib/drydock/state.json; then cat /var/lib/drydock/state.json; fi'",
    )
}

/// The remote text that records the hash of the configuration last pushed to Cloudflare.
pub fn set_hash_cmd(hash: &CloudflareHash) -> RemoteCmd {
    RemoteCmd::literal("sudo /var/lib/drydock/stage/result/bin/drydock-server set-hash").arg(hash)
}

/// The remote text that fetches an app's secrets again. It runs the kept tool as the platform
/// user, with the home and the programs the secrets unit has (`op` is in its profile).
pub fn refresh_cmd(app: &AppName) -> RemoteCmd {
    RemoteCmd::literal(
        "sudo runuser -u drydock -- env HOME=/home/drydock USER=drydock LOGNAME=drydock PATH=/home/drydock/.nix-profile/bin:/nix/var/nix/profiles/default/bin:/usr/bin:/bin /var/lib/drydock/server/bin/drydock-server secrets refresh",
    )
    .arg(app)
}

/// The remote text that prints the names of an app's fetched secrets, one per line, and never
/// a value: the server cuts each line of its secrets file at the `=`.
pub fn secret_names_cmd(app: &AppName) -> RemoteCmd {
    RemoteCmd::literal(
        r#"sudo sh -c 'f=/run/drydock/secrets/app-$1/secrets.env; if test -e "$f"; then sed -n "s/=.*//p" "$f"; fi' sh"#,
    )
    .arg(app)
}

/// The remote text that stops the tunnel connector and removes its run token.
pub fn stop_tunnel_cmd() -> RemoteCmd {
    RemoteCmd::literal("sudo /var/lib/drydock/stage/result/bin/drydock-server stop-tunnel")
}

/// The remote text that deletes a retired app's account and home and, given the serial of the
/// volume's disk, its folder on that volume.
pub fn purge_cmd(app: &AppName, serial: Option<&DiskSerial>) -> RemoteCmd {
    let cmd =
        RemoteCmd::literal("sudo /var/lib/drydock/stage/result/bin/drydock-server purge").arg(app);
    match serial {
        Some(serial) => cmd.arg(serial),
        None => cmd,
    }
}

// The shell text that prints the lists of the login account's toolchain, with `d` its state
// folder: `file <n>` and the `n` bytes of `~/.config/drydock/toolchain.json`; without it, `tree
// <n>` and the bytes of the installed tree's `machine/values.json` when a switch ended well (a tree
// without the marker may be a cut unpack); else `none 0`. The file is read once, so its length
// and its bytes always agree. A lists file that is there and cannot be read (a link to nothing, a
// folder, another owner's file) prints `unreadable 0`, as the server did answer; tree values that
// cannot be read exit 1.
macro_rules! toolchain_lists {
    () => {
        "LC_ALL=C; f=\"$HOME/.config/drydock/toolchain.json\"; if [ -e \"$f\" ] || [ -L \"$f\" ]; then s=file; elif [ -s \"$d/toolchain.applied\" ] && [ -e \"$d/toolchain/machine/values.json\" ]; then s=tree; f=\"$d/toolchain/machine/values.json\"; else s=none; fi; if [ $s = none ]; then echo \"none 0\"; elif x=$(cat \"$f\" 2>/dev/null && echo .); then x=${x%.}; echo \"$s ${#x}\"; printf %s \"$x\"; elif [ $s = file ]; then echo \"unreadable 0\"; else exit 1; fi; "
    };
}

/// The remote text that prints the lists of the login account's toolchain, as
/// `toolchain_read_cmd` does, then its toolchain marker and after it the lock of the tree that
/// switch was given, or nothing more when no toolchain switch has ended well there.
pub fn toolchain_marker_cmd() -> RemoteCmd {
    RemoteCmd::literal(concat!(
        "sh -c 'd=\"$HOME/.local/state/drydock\"; ",
        toolchain_lists!(),
        "[ -s \"$d/toolchain.applied\" ] && cat \"$d/toolchain.applied\" 2>/dev/null && cat \"$d/toolchain/flake.lock\" 2>/dev/null; exit 0'",
    ))
}

/// The remote text that puts standard input in place of the login account's
/// `~/.config/drydock/toolchain.json`, readable by that account only, so a reader sees the old
/// file or the new one. What a cut run left beside it is removed first, as it may have another
/// mode.
pub fn put_toolchain_lists_cmd() -> RemoteCmd {
    RemoteCmd::literal(
        "sh -c 'set -e; c=\"$HOME/.config/drydock\"; mkdir -p \"$c\"; rm -f \"$c/toolchain.json.new\"; umask 077; cat >\"$c/toolchain.json.new\"; mv -f \"$c/toolchain.json.new\" \"$c/toolchain.json\"'",
    )
}

/// The remote text that prints the lists of the login account's toolchain (where they come
/// from, their length and their bytes), then, when a toolchain switch has ended well for that
/// account, the time its marker was written (seconds since 1970) on a line and the lock of the
/// tree it installed. A marker that is there and cannot be read fails it, so it is never taken
/// for none.
pub fn toolchain_read_cmd() -> RemoteCmd {
    RemoteCmd::literal(concat!(
        "sh -c 'd=\"$HOME/.local/state/drydock\"; ",
        toolchain_lists!(),
        "f=\"$d/toolchain.applied\"; [ -s \"$f\" ] || exit 0; { stat -c %Y \"$f\" && cat \"$f\" >/dev/null; } || exit 1; cat \"$d/toolchain/flake.lock\" 2>/dev/null; exit 0'",
    ))
}

/// The marker a switch of `tree` with `values` leaves once it ended well, as
/// `toolchain_marker_cmd` prints it.
pub fn toolchain_marker(tree: &CommitSha, values: &Sha256) -> String {
    format!("{}\n{}\n", tree.as_str(), values.as_str())
}

/// The remote text that prints the login account's `~/.gitconfig`, or nothing when it has none;
/// a file that is there and cannot be read fails it.
pub fn gitconfig_cmd() -> RemoteCmd {
    RemoteCmd::literal(
        "sh -c 'f=\"$HOME/.gitconfig\"; [ -e \"$f\" ] || [ -L \"$f\" ] || exit 0; exec cat \"$f\"'",
    )
}

/// The remote text that puts standard input in place of the login account's `~/.gitconfig`, a
/// link there included, so a reader sees the old file or the new one. A plain file keeps its
/// mode; a new one is 0644, as git makes it.
pub fn put_gitconfig_cmd() -> RemoteCmd {
    RemoteCmd::literal(
        "sh -c 'set -e; f=\"$HOME/.gitconfig\"; rm -f \"$f.new\"; if [ -f \"$f\" ] && [ ! -L \"$f\" ]; then cp -p \"$f\" \"$f.new\"; else umask 022; fi; cat >\"$f.new\"; mv -f \"$f.new\" \"$f\"'",
    )
}

/// The remote text that unpacks the tar on standard input as the account's toolchain tree and
/// runs its `toolchain.sh`, as the login's own account, under a lock of that account; exits
/// `EXIT_LOCK_BUSY` at once when another switch holds it. The marker is removed before the
/// switch and written again, `tree` and `values` on two lines, only once the switch ended well,
/// so a switch that failed or was cut is never taken for done. The lock stays out of what the
/// switch starts.
pub fn toolchain_cmd(tree: &CommitSha, values: &Sha256) -> RemoteCmd {
    RemoteCmd::literal(concat!(
        "sh -c 'set -e; d=\"$HOME/.local/state/drydock\"; mkdir -p \"$d\"; exec 9>>\"$d/toolchain.lock\"; flock -n -E ",
        exit_lock_busy!(),
        " 9; rm -f \"$d/toolchain.applied\"; rm -rf \"$d/toolchain\"; mkdir \"$d/toolchain\"; tar -x -C \"$d/toolchain\"; sh \"$d/toolchain/toolchain.sh\" 9>&-; printf \"%s\\n%s\\n\" \"$1\" \"$2\" >\"$d/toolchain.applied.new\"; mv \"$d/toolchain.applied.new\" \"$d/toolchain.applied\"' sh",
    ))
    .arg(tree)
    .arg(values)
}
