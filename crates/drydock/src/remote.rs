//! The call to a server's program: the server's tree is staged and its program installed when it is
//! not there yet (built on the server, or downloaded from the release when this program was built
//! for one), then `drydock-server plan` or `apply` runs there with the request on standard
//! input. When `ssh` fails or the program exits non-zero the call is "server unreachable" and
//! nothing it printed is parsed; a stage, a build or a fetch that fails on the server has its own message,
//! and a call that finds another run holding the server's lock says so.
//!
//! The staged tree is the one this program carries (`server_tree`). Its name is what the stage's
//! `COMMIT` file holds, so a server that holds that name holds that tree's build, and a change
//! to the tree is the only thing that makes a server be staged again.

use std::time::Duration;

use drydock_core::error::{Error, Result};
use drydock_core::moving::MoveStatus;
use drydock_core::paths::{EXIT_LOCK_BUSY, EXIT_SECRETS_FAILED, EXIT_WAITING};
use drydock_core::process::{
    Output, RemoteCmd, Secret, apply_cmd, boot_id_cmd, build_cmd, fetch_cmd, gitconfig_cmd,
    move_start_cmd, move_status_cmd, plan_cmd, probe_cmd, purge_cmd, put_gitconfig_cmd,
    put_toolchain_lists_cmd, refresh_cmd, restart_cmd, secret_names_cmd, stage_cmd,
    stop_tunnel_cmd, storage_release_cmd, system_keep_cmd, system_packages_cmd, system_start_cmd,
    system_status_cmd, toolchain_cmd, toolchain_marker_cmd, toolchain_read_cmd,
};
use drydock_core::request::{Outcome, Request, RequestStorage};
use drydock_core::system::{PackageList, SystemStatus};
use drydock_core::types::{
    AppName, CommitSha, DiskSerial, Package, Profile, ServerRelease, Sha256, TailscaleVersion,
};
use serde::Deserialize;

use crate::model::{LISTS_FILE, ServerLists, pretty};
use crate::server_tree;
use crate::ssh::Login;
use crate::toolchain_tree;

/// Starts the message of a call in which `ssh` failed or the program exited non-zero.
pub const UNREACHABLE: &str = "server unreachable";

// What `ssh` itself exits with when it cannot reach or log in to the host.
const SSH_FAILED: i32 = 255;
const STDERR_LINES: usize = 10;
// How long one look at a server that updates or restarts may take.
const LOOK: Duration = Duration::from_secs(45);
// What each line starts with that the server's program says of the secrets.
const SECRETS_SAYS: &str = "drydock-secrets: ";

/// What a plan found: the server's steps, or no built server code to ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Planned {
    Steps(Outcome),
    NotInstalled,
}

/// What the last toolchain switch that ended well on a machine left: its marker (empty when
/// none did) and the lock of the tree it was given, kept only when the tree the marker names is
/// this program's tree with that lock: a lock edited after the switch, or one a switch running
/// beside the read left, is not one any switch ended well with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Held {
    pub marker: String,
    pub lock: Option<Vec<u8>>,
}

impl Held {
    pub(crate) fn new(marker: String, lock: Option<Vec<u8>>) -> Held {
        let tree = marker.lines().next();
        let lock = lock.filter(|lock| tree == Some(toolchain_tree::name_with(lock).as_str()));
        Held { marker, lock }
    }

    /// The two lines of the marker and, after them, the lock, as the marker's read prints them.
    pub(crate) fn of(printed: Vec<u8>) -> Held {
        let split = (printed.iter().enumerate())
            .filter(|(_, b)| **b == b'\n')
            .nth(1)
            .map_or(printed.len(), |(at, _)| at + 1);
        let (marker, lock) = printed.split_at(split);
        Held::new(
            String::from_utf8_lossy(marker).into_owned(),
            (!lock.is_empty()).then(|| lock.to_vec()),
        )
    }
}

/// When the last toolchain switch that ended well on a machine wrote its marker, and the lock
/// beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Switched {
    /// Seconds since 1970.
    pub at: u64,
    /// The lock of the tree it installed. As on this Mac, it is not checked against the
    /// marker's name, which another drydock's tree changes.
    pub lock: Option<Vec<u8>>,
}

/// What one read of a server's marker tells: the marker and the lock beside it, and the lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkerAndLists {
    pub held: Held,
    pub lists: HeldLists,
}

/// What one read of a server tells of its toolchain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerToolchain {
    /// `None` when no switch ended well.
    pub switched: Option<Switched>,
    pub lists: HeldLists,
}

/// A server's lists, as its read found them, without `base` and `private`, which every server
/// has, and without repeats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeldLists {
    /// The server's lists file.
    Recorded(ServerLists),
    /// No file: what the last switch that ended well was given, which never says `identity`.
    Installed(ServerLists),
    /// No file and no switch that ended well.
    Absent,
    /// The file, or the installed tree's values, is not valid, or the file cannot be read: which
    /// file, and what and where.
    Invalid(String),
}

// The lists of `machine/values.json`, which holds more than them.
#[derive(Deserialize)]
struct TreeLists {
    profiles: Vec<Profile>,
    packages: Vec<Package>,
}

const TREE_VALUES: &str = "~/.local/state/drydock/toolchain/machine/values.json";

pub struct Remote<'a> {
    login: &'a Login<'a>,
    release: Option<ServerRelease>,
}

impl<'a> Remote<'a> {
    pub fn new(login: &'a Login<'a>) -> Remote<'a> {
        Remote::with_release(login, server_tree::release())
    }

    /// A `Remote` that installs the server's program from `release`, or, with none, builds the
    /// tree on the server.
    pub fn with_release(login: &'a Login<'a>, release: Option<ServerRelease>) -> Remote<'a> {
        Remote { login, release }
    }

    /// Asks the server's program what it would do. Nothing is sent to the server but the probe
    /// and the request: a server without the built code is `NotInstalled`.
    pub fn plan(&self, request: &Request) -> Result<Planned> {
        let built = self.built()?;
        if built.as_deref() != Some(server_tree::name().as_str()) {
            return Ok(Planned::NotInstalled);
        }
        self.program(plan_cmd(), request).map(Planned::Steps)
    }

    /// Stages and builds the server code first when the server does not hold it.
    pub fn apply(&self, request: &Request) -> Result<Outcome> {
        self.install_if_missing()?;
        self.program(apply_cmd(), request)
    }

    /// Deletes the account and home of an app the server's program already retired (an `apply`
    /// whose request no longer holds it) and, given the serial of the volume's disk, its folder
    /// on that volume. Returns what the server printed: the purge's own lines, or the note that
    /// the app has nothing to purge.
    pub fn purge(&self, app: &AppName, serial: Option<&DiskSerial>) -> Result<String> {
        let out = self.login.run(&purge_cmd(app, serial))?;
        self.step(&out, "the purge on the server failed")?;
        Ok(plain(String::from_utf8_lossy(&out.stdout).trim()))
    }

    /// Has the server read the app's secrets from its Environment again. Gives what the server
    /// says of it, but for the line that says all went well; the error is what it says of a read
    /// that failed.
    pub fn read_secrets(&self, app: &AppName) -> Result<Vec<String>> {
        let out = self.login.run(&refresh_cmd(app))?;
        let said = plain(&String::from_utf8_lossy(&out.stdout));
        let said: Vec<String> = said
            .lines()
            .filter_map(|line| line.strip_prefix(SECRETS_SAYS))
            .filter(|line| *line != format!("{app}: written"))
            .map(str::to_owned)
            .collect();
        match out.status {
            EXIT_WAITING | EXIT_SECRETS_FAILED if !said.is_empty() => {
                Err(Error::failure(said.join("\n")))
            }
            _ => self
                .step(&out, "the server could not read the secrets")
                .map(|()| said),
        }
    }

    /// The names of the secrets the server has loaded for the app, never a value.
    pub fn secret_names(&self, app: &AppName) -> Result<Vec<String>> {
        let out = self.login.run(&secret_names_cmd(app))?;
        self.step(&out, "the names of the secrets could not be read")?;
        let names = plain(&String::from_utf8_lossy(&out.stdout));
        Ok(names.lines().map(str::to_owned).collect())
    }

    /// Stops the tunnel connector and takes its run token away, so that Cloudflare sees no
    /// connection when the tunnel is destroyed. Stages and builds the server code first when the
    /// server does not hold it. Safe to repeat.
    /// Returns the server's line: `tunnel stopped` or `tunnel: already stopped`.
    pub fn stop_tunnel(&self) -> Result<String> {
        self.install_if_missing()?;
        let out = self.login.run(&stop_tunnel_cmd())?;
        self.step(&out, "the tunnel could not be stopped on the server")?;
        Ok(plain(String::from_utf8_lossy(&out.stdout).trim()))
    }

    /// `stop_tunnel` with the code the server holds: nothing is staged or built, so a server
    /// that does not know the command fails it; a server that does not answer within
    /// `time` is given up.
    pub fn stop_tunnel_held(&self, time: Duration) -> Result<String> {
        let out = self.login.run_within(&stop_tunnel_cmd(), time)?;
        self.step(&out, "the tunnel could not be stopped on the server")?;
        Ok(plain(String::from_utf8_lossy(&out.stdout).trim()))
    }

    /// Stops the apps' sessions and unmounts the volume with the code the server holds. A server
    /// that `ssh` cannot reach, or that does not answer within `time`, is "the server did not
    /// answer"; a release that fails says what the server said. Safe to repeat.
    pub fn release_storage_held(&self, time: Duration) -> Result<String> {
        let no_answer = || Error::failure("the server did not answer");
        let out = self
            .login
            .run_within(&storage_release_cmd(), time)
            .map_err(|_| no_answer())?;
        if out.status == SSH_FAILED {
            return Err(no_answer());
        }
        self.step(&out, "the release on the server failed")?;
        Ok(plain(String::from_utf8_lossy(&out.stdout).trim()))
    }

    /// What the server says of itself as a machine; `None` when its program is not there or does
    /// not know the question. An error is a server that did not answer.
    pub fn system_status(&self) -> Result<Option<SystemStatus>> {
        let out = self.login.run_within(&system_status_cmd(), LOOK)?;
        if out.status == SSH_FAILED {
            return Err(self.ssh_failed(&out));
        }
        let status = (out.status == 0)
            .then(|| serde_json::from_slice::<SystemStatus>(&out.stdout).ok())
            .flatten();
        // The server's free text reaches the person's terminal.
        Ok(status.map(|mut status| {
            let words = (status.restart.packages.iter_mut())
                .chain(&mut status.unmet)
                .chain(&mut status.tailscale_version)
                .chain(
                    status
                        .ubuntu
                        .iter_mut()
                        .filter_map(|step| step.why.as_mut()),
                )
                .chain(
                    (status.tailscale.iter_mut())
                        .flat_map(|step| [step.why.as_mut(), step.from.as_mut()])
                        .flatten(),
                );
            words.for_each(|word| *word = plain(word));
            status
        }))
    }

    /// What an update of Ubuntu's packages would change; it changes nothing.
    pub fn system_packages(&self) -> Result<PackageList> {
        let out = self.login.run(&system_packages_cmd())?;
        self.step(&out, "the server could not list Ubuntu's packages")?;
        let mut list: PackageList = serde_json::from_slice(&out.stdout)
            .map_err(|_| Error::failure("the server's answer is not a list of packages"))?;
        for change in &mut list.packages {
            for word in [&mut change.name, &mut change.to]
                .into_iter()
                .chain(&mut change.from)
            {
                *word = plain(word);
            }
        }
        (list.blocked_by.iter_mut().chain(&mut list.stale)).for_each(|word| *word = plain(word));
        Ok(list)
    }

    /// Has the server update Ubuntu's packages and move Tailscale to `to` by itself; one that
    /// already does goes on with that. False when the connection failed, which leaves open whether
    /// the server heard it: it is safe to ask again.
    pub fn start_update(&self, to: &TailscaleVersion) -> Result<bool> {
        let out = self.login.run(&system_start_cmd(to))?;
        if out.status == SSH_FAILED {
            return Ok(false);
        }
        self.step(&out, "the server could not start its update")
            .map(|()| true)
    }

    /// Tells the server that this login was made while Tailscale `running` runs. Gives the
    /// server's line; the error is what it says of a word it does not take.
    pub fn keep_tailscale(&self, running: &TailscaleVersion) -> Result<String> {
        let out = self.login.run_within(&system_keep_cmd(running), LOOK)?;
        self.step(
            &out,
            "the server did not take the word that keeps Tailscale",
        )?;
        Ok(plain(String::from_utf8_lossy(&out.stdout).trim()))
    }

    /// Where the server's move of `/data` to another volume stands; `None` when its program is not
    /// there or does not know the question. An error is a server that did not answer.
    pub fn move_status(&self) -> Result<Option<MoveStatus>> {
        let out = self.login.run_within(&move_status_cmd(), LOOK)?;
        if out.status == SSH_FAILED {
            return Err(self.ssh_failed(&out));
        }
        let status = (out.status == 0)
            .then(|| serde_json::from_slice::<MoveStatus>(&out.stdout).ok())
            .flatten();
        // The server's free text reaches the person's terminal.
        Ok(status.map(|mut status| {
            if let Some(step) = &mut status.step {
                let names = step
                    .not_back
                    .iter_mut()
                    .map(|container| &mut container.name);
                names
                    .chain(&mut step.why)
                    .for_each(|word| *word = plain(word));
            }
            status
        }))
    }

    /// Has the server move `/data` from one volume to the other by itself; one that already does
    /// goes on with that. False when the connection failed, which leaves open whether the server
    /// heard it: it is safe to ask again.
    pub fn start_move(&self, from: &RequestStorage, to: &RequestStorage) -> Result<bool> {
        let out = self.login.run(&move_start_cmd(from, to))?;
        if out.status == SSH_FAILED {
            return Ok(false);
        }
        self.step(&out, "the server did not start the move")
            .map(|()| true)
    }

    /// The id of the machine's running boot.
    pub fn boot_id(&self) -> Result<String> {
        let out = self.login.run_within(&boot_id_cmd(), LOOK)?;
        self.step(&out, "the server did not say which start it runs")?;
        Ok(plain(String::from_utf8_lossy(&out.stdout).trim()))
    }

    /// Restarts the machine, unless another run holds the server's lock. The connection may end
    /// before the answer, which is no failure: `boot_id` says whether the machine started again.
    pub fn restart(&self) -> Result<()> {
        let out = self.login.run(&restart_cmd())?;
        if out.status == SSH_FAILED {
            return Ok(());
        }
        self.step(&out, "the server could not be restarted")
    }

    /// The marker of the login account's toolchain, the lock of the tree it names, and the
    /// account's lists.
    pub fn read_marker_and_lists(&self) -> Result<MarkerAndLists> {
        const UNREAD: &str = "the toolchain marker could not be read";
        let out = self.login.run(&toolchain_marker_cmd())?;
        self.step(&out, UNREAD)?;
        let (lists, rest) = self
            .held_lists(&out.stdout)
            .ok_or_else(|| Error::failure(UNREAD))?;
        Ok(MarkerAndLists {
            held: Held::of(rest.to_vec()),
            lists,
        })
    }

    /// Puts `lists` in place of the login account's lists file.
    pub fn put_toolchain_lists(&self, lists: &ServerLists) -> Result<()> {
        let out = self
            .login
            .run_stdin_bytes(&put_toolchain_lists_cmd(), pretty(lists).into_bytes())?;
        self.step(&out, "the server's toolchain lists could not be written")
    }

    /// When the last toolchain switch that ended well for the login's account wrote its marker,
    /// the lock beside it, and that account's lists: one call.
    pub fn read_toolchain(&self) -> Result<ServerToolchain> {
        const UNREAD: &str = "the toolchain marker could not be read";
        let out = self.login.run(&toolchain_read_cmd())?;
        self.step(&out, UNREAD)?;
        let (lists, rest) = self
            .held_lists(&out.stdout)
            .ok_or_else(|| Error::failure(UNREAD))?;
        if rest.is_empty() {
            return Ok(ServerToolchain {
                switched: None,
                lists,
            });
        }
        let mut lines = rest.splitn(2, |b| *b == b'\n');
        let at = (lines.next())
            .and_then(|time| std::str::from_utf8(time).ok()?.trim().parse().ok())
            .ok_or_else(|| Error::failure(UNREAD))?;
        let lock = lines.next().filter(|lock| !lock.is_empty());
        Ok(ServerToolchain {
            switched: Some(Switched {
                at,
                lock: lock.map(<[u8]>::to_vec),
            }),
            lists,
        })
    }

    // The lists part of a toolchain read (`<source> <length>` on a line, then that many bytes),
    // and what follows it; `None` when it is not one.
    fn held_lists<'o>(&self, printed: &'o [u8]) -> Option<(HeldLists, &'o [u8])> {
        let end = printed.iter().position(|b| *b == b'\n')?;
        let (source, length) = std::str::from_utf8(&printed[..end]).ok()?.split_once(' ')?;
        let (text, rest) = printed[end + 1..].split_at_checked(length.parse().ok()?)?;
        // What the server's file says reaches the person's terminal.
        let invalid = |file: &str, e: serde_json::Error| {
            HeldLists::Invalid(plain(&format!("{}:{file}: {e}", self.server())))
        };
        let lists = match source {
            "none" => HeldLists::Absent,
            "unreadable" => {
                HeldLists::Invalid(format!("{}:{LISTS_FILE}: cannot be read", self.server()))
            }
            "file" => match serde_json::from_slice::<ServerLists>(text) {
                Ok(file) => HeldLists::Recorded(ServerLists::kept(&file.profiles, &file.packages)),
                Err(e) => invalid(LISTS_FILE, e),
            },
            "tree" => match serde_json::from_slice::<TreeLists>(text) {
                Ok(tree) => HeldLists::Installed(ServerLists::kept(&tree.profiles, &tree.packages)),
                Err(e) => invalid(TREE_VALUES, e),
            },
            _ => return None,
        };
        Some((lists, rest))
    }

    /// Whether the server holds the build of the tree this program carries.
    pub fn is_current(&self) -> Result<bool> {
        Ok(self.built()?.as_deref() == Some(server_tree::name().as_str()))
    }

    // The server's name: the first label of the host the login goes to.
    fn server(&self) -> &str {
        self.login.host().split('.').next().unwrap_or_default()
    }

    /// Unpacks `tar` as the login's toolchain tree and switches to it; the marker then holds
    /// `tree` and `values`. Gives the warnings of a switch that ended well.
    pub fn apply_toolchain(
        &self,
        tar: Vec<u8>,
        tree: &CommitSha,
        values: &Sha256,
    ) -> Result<Vec<String>> {
        let out = self
            .login
            .run_stdin_bytes(&toolchain_cmd(tree, values), tar)?;
        self.step(&out, "the toolchain switch on the server failed")?;
        Ok(toolchain_warnings(&out.stderr))
    }

    /// The login account's `~/.gitconfig`: empty when it has none.
    pub fn gitconfig(&self) -> Result<Vec<u8>> {
        let out = self.login.run(&gitconfig_cmd())?;
        self.step(&out, "the server's ~/.gitconfig could not be read")?;
        Ok(out.stdout)
    }

    /// Puts `bytes` in place of the login account's `~/.gitconfig`.
    pub fn put_gitconfig(&self, bytes: Vec<u8>) -> Result<()> {
        let out = self.login.run_stdin_bytes(&put_gitconfig_cmd(), bytes)?;
        self.step(&out, "the server's ~/.gitconfig could not be written")
    }

    /// Stages and builds the server code, unless the server holds this tree's build.
    pub fn install_if_missing(&self) -> Result<()> {
        if self.is_current()? {
            return Ok(());
        }
        self.install(&server_tree::name())
    }

    fn program(&self, program: RemoteCmd, request: &Request) -> Result<Outcome> {
        // The request may hold a token: it is held as a secret, and reaches `ssh` as standard input.
        let input = Secret::text(serde_json::to_string(request)?)?;
        let out = self.login.run_stdin_secret(&program, input)?;
        match out.status {
            0 => {}
            SSH_FAILED => return Err(self.ssh_failed(&out)),
            status => return Err(failed(UNREACHABLE, status, &out)),
        }
        let mut outcome = std::str::from_utf8(&out.stdout)
            .ok()
            .and_then(|text| Outcome::parse(text).ok())
            .ok_or_else(|| Error::failure("the server's answer is not a result"))?;
        // The server's free text reaches the person's terminal.
        if let Some(failure) = &mut outcome.failed {
            failure.message = plain(&failure.message);
        }
        outcome
            .notes
            .iter_mut()
            .for_each(|note| *note = plain(note));
        Ok(outcome)
    }

    /// Whether the server answers a login: its probe gets through, whatever it finds there.
    pub fn answers(&self) -> bool {
        self.built().is_ok()
    }

    // The name of the server code the server holds a build of, `None` when it holds none. Asked
    // every call, so a server that was rebuilt since the last call is staged again.
    fn built(&self) -> Result<Option<String>> {
        let probe = self.login.run(&probe_cmd())?;
        if probe.status == SSH_FAILED {
            return Err(self.ssh_failed(&probe));
        }
        Ok((probe.status == 0).then(|| String::from_utf8_lossy(&probe.stdout).trim().to_owned()))
    }

    fn install(&self, name: &CommitSha) -> Result<()> {
        let staged = self
            .login
            .run_stdin_bytes(&stage_cmd(name), server_tree::tar()?)?;
        self.step(&staged, "the server code could not be staged")?;
        let (cmd, what) = match &self.release {
            Some(release) => (
                fetch_cmd(release),
                "the server program could not be installed",
            ),
            None => (build_cmd(), "the build on the server failed"),
        };
        self.step(&self.login.run(&cmd)?, what)
    }

    // A stage or a build that ended: `ssh`'s own failure is an unreachable server, any other
    // status is the step's, or the lock's.
    fn step(&self, out: &Output, what: &str) -> Result<()> {
        match out.status {
            0 => Ok(()),
            SSH_FAILED => Err(self.ssh_failed(out)),
            status => Err(failed(what, status, out)),
        }
    }

    // `ssh` failed itself. A connection that was not made, or that timed out, is a host that does
    // not answer, said in words of its own; any other failure (a refused login, a changed host
    // key) keeps what ssh said.
    fn ssh_failed(&self, out: &Output) -> Error {
        let said = String::from_utf8_lossy(&out.stderr);
        if !said.contains("connect to host") && !said.contains("timed out") {
            return failed(UNREACHABLE, out.status, out);
        }
        let name = self.server();
        Error::failure(format!(
            "No response from {name}. Check it is online, then run again"
        ))
    }
}

// What a call failed at and the last lines it said: the sudo or the build message a person acts
// on. A call that found the server's lock taken says so, in words of its own. That no token is
// in what it said holds because `drydock-server` takes tokens on standard input and prints none;
// a change that makes it echo the request must change this.
fn failed(what: &str, status: i32, out: &Output) -> Error {
    if status == EXIT_LOCK_BUSY {
        return Error::failure(
            "another run on the server is still working: run the same command again when it ends",
        );
    }
    said_failed(what, status, out)
}

/// What a program failed at and the last lines of its standard error. Only standard error is
/// shown, never standard output (a program's document may be partial).
pub(crate) fn said_failed(what: &str, status: i32, out: &Output) -> Error {
    let said = String::from_utf8_lossy(&out.stderr);
    let lines: Vec<&str> = said.lines().collect();
    let tail = plain(
        lines[lines.len().saturating_sub(STDERR_LINES)..]
            .join("\n")
            .trim(),
    );
    if tail.is_empty() {
        Error::failure(format!("{what} (status {status})"))
    } else {
        Error::failure(format!("{what} (status {status}): {tail}"))
    }
}

/// The lines `toolchain.sh` warns with on standard error after a switch that still ends well, in
/// order and made plain.
pub(crate) fn toolchain_warnings(said: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(said)
        .lines()
        .filter(|line| line.starts_with("toolchain.sh: warning:"))
        .map(plain)
        .collect()
}

/// Text from outside (a server, a vendor, a program) with its control characters, but the line
/// break, replaced; the one word for what a person's screen may be shown.
pub(crate) fn plain(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() && c != '\n' { '?' } else { c })
        .collect()
}
