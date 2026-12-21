//! Logging in to a server as its admin. The admin key is held for one login by an `ssh-agent`
//! of drydock's own, in a folder only its owner can enter, and `ssh` is told to use that agent
//! alone, to read no configuration, and to trust one host key: the one the files record, or,
//! when none is recorded yet, the first it is shown (the tailnet name that reaches the machine
//! is what makes that first sight trustworthy). The agent and the folder end with the login.

use std::fs;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use drydock_core::error::{Error, Result};
use drydock_core::process::{Cmd, Held, Output, Program, RemoteCmd, Runner, Secret};
use drydock_core::types::DeployKey;

use crate::private::PrivateDir;

// The agent forgets the key after the login's window and this margin (one more try may begin
// at the end of the window). A drydock killed alone, with no signal to its process group, leaves
// the agent process; it holds the key no longer than that.
const MARGIN: Duration = Duration::from_secs(60);

// A socket path is at most about a hundred bytes: the folder is the system's temporary one.
const SOCKET: &str = "a";
const KNOWN_HOSTS: &str = "known_hosts";
const READY: Duration = Duration::from_secs(5);

pub struct Login<'a> {
    runner: &'a Runner,
    // Before the folder: the agent ends, and then its socket goes with the folder. Dropping a
    // `Login` on any path, a cancelled one too, kills the agent.
    _agent: Held,
    dir: PrivateDir,
    host: String,
    pinned: bool,
}

impl<'a> Login<'a> {
    /// Starts the agent with `admin_key` in it for `window` and a margin. `pinned` is the host
    /// key on record for `host`.
    pub fn start(
        runner: &'a Runner,
        admin_key: &Secret,
        host: &str,
        pinned: Option<&DeployKey>,
        window: Duration,
    ) -> Result<Login<'a>> {
        if let Some(key) = pinned.filter(|key| !key.as_str().starts_with("ssh-ed25519 ")) {
            let kind = key.as_str().split_whitespace().next().unwrap_or_default();
            return Err(Error::failure(format!(
                "the host key on record for {host} is {kind}, and drydock trusts ssh-ed25519 keys only: delete the field \"host key\" of the server's item in 1Password, and the next login learns the machine's own"
            )));
        }
        let dir = PrivateDir::new("drydock-ssh")?;
        dir.remove_stale();
        let socket = dir.path(SOCKET);
        let known = pinned
            .map(|key| format!("{host} {key}\n"))
            .unwrap_or_default();
        dir.write(KNOWN_HOSTS, known.as_bytes())?;
        let mut agent = runner.hold(Cmd::new(Program::SshAgent).args(["-D", "-a"]).arg(&socket))?;
        wait_until_listening(&mut agent, &socket)?;
        let loaded = runner.run(
            Cmd::new(Program::SshAdd)
                .args(["-t", &(window + MARGIN).as_secs().to_string(), "-"])
                .agent(&socket)?
                .stdin_secret_ref(admin_key),
        )?;
        if loaded.status != 0 {
            return Err(Error::failure(
                "the admin key could not be put in the agent",
            ));
        }
        Ok(Login {
            runner,
            _agent: agent,
            dir,
            host: host.to_owned(),
            pinned: pinned.is_some(),
        })
    }

    /// Runs `remote` on the host as `admin`. A host key that differs from the recorded one
    /// is refused, with no way to answer yes.
    pub fn run(&self, remote: &RemoteCmd) -> Result<Output> {
        self.runner.run(self.ssh(remote))
    }

    /// `run`, but an `ssh` still running after `time` is killed and the run is an error.
    pub fn run_within(&self, remote: &RemoteCmd, time: Duration) -> Result<Output> {
        self.runner.run(self.ssh(remote).within(time))
    }

    /// `run` with `input` on the remote command's standard input; it is never in an argument.
    pub fn run_stdin_secret(&self, remote: &RemoteCmd, input: Secret) -> Result<Output> {
        self.runner.run(self.ssh(remote).stdin_secret(input))
    }

    /// `run` with `input` on the remote command's standard input.
    pub fn run_stdin_bytes(&self, remote: &RemoteCmd, input: Vec<u8>) -> Result<Output> {
        self.runner.run(self.ssh(remote).stdin_bytes(input))
    }

    fn ssh(&self, remote: &RemoteCmd) -> Cmd {
        let socket = self.dir.path(SOCKET);
        let known = self.dir.path(KNOWN_HOSTS);
        let strict = if self.pinned { "yes" } else { "accept-new" };
        Cmd::new(Program::Ssh)
            .args(["-F", "/dev/null", "-T"])
            .args(["-o", "BatchMode=yes", "-o", "ConnectTimeout=15"])
            // A path that dies silently ends the ssh in about a minute, not when TCP gives up.
            .args([
                "-o",
                "ServerAliveInterval=15",
                "-o",
                "ServerAliveCountMax=4",
            ])
            // Only the agent's key is offered: no ~/.ssh/id_* of the person's.
            .args(["-o", "IdentityFile=none"])
            // The first sight records one ed25519 key and nothing adds others to the file.
            .args([
                "-o",
                "HostKeyAlgorithms=ssh-ed25519",
                "-o",
                "UpdateHostKeys=no",
            ])
            .args(["-o", "ForwardAgent=no", "-o", "ClearAllForwardings=yes"])
            .args(["-o", "HashKnownHosts=no"])
            .args(["-o", "GlobalKnownHostsFile=/dev/null"])
            .arg(format!("-oIdentityAgent={}", socket.display()))
            .arg(format!("-oUserKnownHostsFile={}", known.display()))
            .arg(format!("-oStrictHostKeyChecking={strict}"))
            .arg("--")
            .arg(format!("admin@{}", self.host))
            .arg(remote.as_str())
    }

    /// The host this login is to.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The host key `ssh` trusted in the last login: the recorded one, or the one it learned.
    pub fn host_key(&self) -> Result<DeployKey> {
        let text = fs::read_to_string(self.dir.path(KNOWN_HOSTS))
            .map_err(|_| Error::failure("ssh kept no host key"))?;
        let line = text.lines().find(|l| !l.starts_with('#'));
        let mut fields = line.unwrap_or_default().split_whitespace().skip(1);
        let key = fields.next().zip(fields.next());
        key.and_then(|(algorithm, body)| DeployKey::try_from(format!("{algorithm} {body}")).ok())
            .ok_or_else(|| {
                Error::failure(format!(
                    "{} showed a host key of a kind drydock does not record",
                    self.host
                ))
            })
    }
}

// `ssh-agent -D` stays in the foreground and answers on its socket once it listens.
fn wait_until_listening(agent: &mut Held, socket: &Path) -> Result<()> {
    let end = Instant::now() + READY;
    while UnixStream::connect(socket).is_err() {
        if agent.has_ended() || Instant::now() >= end {
            return Err(Error::failure("cannot start an ssh-agent"));
        }
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}
