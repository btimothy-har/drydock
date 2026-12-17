//! The one place that starts programs, and the one type that carries a secret.
//!
//! A `Secret` can be read only here, so it reaches a child on its standard input or, for
//! `op` on the server, in `OP_SERVICE_ACCOUNT_TOKEN`, or a private file by `write_private`;
//! it cannot reach an argument or a log. Nothing else in the crate uses
//! `std::process::Command`.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{BufRead, Read, Write};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::error::{Error, Result};
use crate::files;
use crate::paths::{NIX_BIN, build_script, stage_script};
use crate::types::{
    AdminUser, AppName, CloudflareHash, CommitSha, DeployKey, HostAddress, WorkspaceLabel,
};

const OP_TOKEN_ENV: &str = "OP_SERVICE_ACCOUNT_TOKEN";
const TF_WORKSPACE_ENV: &str = "TF_WORKSPACE";
const REAL_OP_ENV: &str = "DRYDOCK_REAL_OP";

// What a `tofu` child may be given in its environment (the passphrase of the state's
// encryption and the vendors' credentials), and every inherited name it never inherits, so
// an ambient `TF_CLI_ARGS`, `TF_DATA_DIR` or credential of the owner's shell cannot steer it.
const TOFU_GIVEN: [&str; 4] = ["TF_VAR_", "VULTR_", "TAILSCALE_", "CLOUDFLARE_"];
const TOFU_DROPPED: [&str; 4] = ["TF_", "VULTR_", "TAILSCALE_", "CLOUDFLARE_"];

// What a server child inherits from the current process; every other variable is dropped.
const SERVER_ENV: [&str; 4] = ["PATH", "HOME", "XDG_RUNTIME_DIR", "LANG"];

/// What makes git or gh use a repository other than the one in the working folder.
pub const REPO_ENV: [&str; 7] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_NAMESPACE",
    "GH_REPO",
];

/// The programs drydock starts. On the Mac each can be replaced through its `DRYDOCK_*` variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    Op,
    Ssh,
    Git,
    Gh,
    Nix,
    Curl,
    Cloudflared,
    Tailscale,
    Runuser,
    Systemctl,
    Useradd,
    Usermod,
    Userdel,
    Loginctl,
    SystemdTmpfiles,
    ApparmorParser,
    Id,
    Tofu,
    Age,
    AgeKeygen,
    SshKeygen,
    SshAgent,
    SshAdd,
    Sh,
}

impl Program {
    pub fn name(self) -> &'static str {
        match self {
            Program::Op => "op",
            Program::Ssh => "ssh",
            Program::Git => "git",
            Program::Gh => "gh",
            Program::Nix => "nix",
            Program::Curl => "curl",
            Program::Cloudflared => "cloudflared",
            Program::Tailscale => "tailscale",
            Program::Runuser => "runuser",
            Program::Systemctl => "systemctl",
            Program::Useradd => "useradd",
            Program::Usermod => "usermod",
            Program::Userdel => "userdel",
            Program::Loginctl => "loginctl",
            Program::SystemdTmpfiles => "systemd-tmpfiles",
            Program::ApparmorParser => "apparmor_parser",
            Program::Id => "id",
            Program::Tofu => "tofu",
            Program::Age => "age",
            Program::AgeKeygen => "age-keygen",
            Program::SshKeygen => "ssh-keygen",
            Program::SshAgent => "ssh-agent",
            Program::SshAdd => "ssh-add",
            Program::Sh => "sh",
        }
    }

    pub fn env_var(self) -> &'static str {
        match self {
            Program::Op => "DRYDOCK_OP",
            Program::Ssh => "DRYDOCK_SSH",
            Program::Git => "DRYDOCK_GIT",
            Program::Gh => "DRYDOCK_GH",
            Program::Nix => "DRYDOCK_NIX",
            Program::Curl => "DRYDOCK_CURL",
            Program::Cloudflared => "DRYDOCK_CLOUDFLARED",
            Program::Tailscale => "DRYDOCK_TAILSCALE",
            Program::Runuser => "DRYDOCK_RUNUSER",
            Program::Systemctl => "DRYDOCK_SYSTEMCTL",
            Program::Useradd => "DRYDOCK_USERADD",
            Program::Usermod => "DRYDOCK_USERMOD",
            Program::Userdel => "DRYDOCK_USERDEL",
            Program::Loginctl => "DRYDOCK_LOGINCTL",
            Program::SystemdTmpfiles => "DRYDOCK_SYSTEMD_TMPFILES",
            Program::ApparmorParser => "DRYDOCK_APPARMOR_PARSER",
            Program::Id => "DRYDOCK_ID",
            Program::Tofu => "DRYDOCK_TOFU",
            Program::Age => "DRYDOCK_AGE",
            Program::AgeKeygen => "DRYDOCK_AGE_KEYGEN",
            Program::SshKeygen => "DRYDOCK_SSH_KEYGEN",
            Program::SshAgent => "DRYDOCK_SSH_AGENT",
            Program::SshAdd => "DRYDOCK_SSH_ADD",
            Program::Sh => "DRYDOCK_SH",
        }
    }
}

/// Bytes that must not be printed or put in an argument. Deliberately not `Clone`,
/// `Display` or `Serialize`.
pub struct Secret(Vec<u8>);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

fn token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'=' | b'+' | b'/' | b'-')
}

impl Secret {
    // For this crate's own conversions only: no one outside can read the bytes.
    pub(crate) fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// A token: one or more of `A-Za-z0-9._=+/-`. The error never repeats the value.
    pub fn token(value: String) -> Result<Secret> {
        if !value.is_empty() && value.bytes().all(token_byte) {
            Ok(Secret(value.into_bytes()))
        } else {
            Err(Error::failure(
                "a token must be one or more of A-Za-z0-9._=+/-",
            ))
        }
    }

    /// Any non-empty text, such as a field of a 1Password item. Like every `Secret` it reaches
    /// a child only on standard input, in the environment or in a private file.
    pub fn text(value: String) -> Result<Secret> {
        if value.is_empty() {
            return Err(Error::failure("a secret text must not be empty"));
        }
        Ok(Secret(value.into_bytes()))
    }

    /// One line, checked like a token. `None` for an empty line or the end of input.
    pub fn read_line(from: &mut impl BufRead) -> Result<Option<Secret>> {
        let mut line = String::new();
        from.read_line(&mut line)
            .map_err(|_| Error::failure("cannot read a token from standard input"))?;
        let line = line.strip_suffix('\n').unwrap_or(&line);
        if line.is_empty() {
            Ok(None)
        } else {
            Secret::token(line.to_owned()).map(Some)
        }
    }

    /// The header line `curl --header @-` reads from standard input, so a bearer token
    /// reaches curl without an argument. `stdin_secret` ends the line.
    pub fn header(&self) -> Secret {
        let mut line = b"Authorization: Bearer ".to_vec();
        line.extend_from_slice(&self.0);
        Secret(line)
    }

    /// The body of a form, `name=value` pairs joined by `&`, for a program that reads it on
    /// standard input. A value with a byte outside `A-Za-z0-9._-` is refused, since the body
    /// is not encoded; the error never repeats it.
    pub fn form_body(fields: &[(&str, &Secret)]) -> Result<Secret> {
        let mut body = Vec::new();
        for (name, value) in fields {
            if !value
                .0
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
            {
                return Err(Error::failure(format!(
                    "the form field {name} has a character outside A-Za-z0-9._-"
                )));
            }
            if !body.is_empty() {
                body.push(b'&');
            }
            body.extend_from_slice(name.as_bytes());
            body.push(b'=');
            body.extend_from_slice(&value.0);
        }
        Ok(Secret(body))
    }

    /// Writes the value to `path` for its owner alone: the file is 0600 and a folder made
    /// for it 0700, by rename so a reader never sees half of it and a link at `path` is
    /// replaced, not followed. The error names the path, never the value.
    pub fn write_private(&self, path: &Path) -> Result<()> {
        files::write_atomic(path, &self.0, 0o600, 0o700)
    }

    /// Whether the value is one line that begins with `prefix`; the value stays unreadable.
    pub fn is_line_starting(&self, prefix: &str) -> bool {
        self.0.starts_with(prefix.as_bytes()) && !self.0.iter().any(|b| matches!(b, b'\n' | b'\r'))
    }

    /// The value as a deploy key: the public half of a key pair, which 1Password hands over as
    /// a field and so arrives as a `Secret`. A private key is not a deploy key, so none leaves
    /// this way, and the error never repeats the value.
    pub fn deploy_key(&self) -> Result<DeployKey> {
        std::str::from_utf8(&self.0)
            .ok()
            .and_then(|text| DeployKey::try_from(text.trim_end().to_owned()).ok())
            .ok_or_else(|| Error::failure("the value is not a public ssh key"))
    }

    fn bytes(&self) -> &[u8] {
        &self.0
    }
}

#[derive(Debug)]
enum Stdin {
    // JSON with secrets filled in: written as it is, with no newline added.
    Template(Secret),
    Null,
    Bytes(Vec<u8>),
    Secret(Secret),
}

/// A program, its arguments and what to feed it on standard input.
#[derive(Debug)]
pub struct Cmd {
    program: Program,
    args: Vec<OsString>,
    stdin: Stdin,
    op_token: Option<Secret>,
    workspace: Option<String>,
    dir: Option<PathBuf>,
    env: Vec<(String, Secret)>,
    detached: Option<(PathBuf, PathBuf)>,
}

impl Cmd {
    pub fn new(program: Program) -> Cmd {
        Cmd {
            program,
            args: Vec::new(),
            stdin: Stdin::Null,
            op_token: None,
            workspace: None,
            dir: None,
            env: Vec::new(),
            detached: None,
        }
    }

    pub fn arg(mut self, a: impl AsRef<OsStr>) -> Cmd {
        self.args.push(a.as_ref().to_owned());
        self
    }

    pub fn args(mut self, a: impl IntoIterator<Item = impl AsRef<OsStr>>) -> Cmd {
        self.args
            .extend(a.into_iter().map(|a| a.as_ref().to_owned()));
        self
    }

    pub fn stdin_bytes(mut self, b: Vec<u8>) -> Cmd {
        self.stdin = Stdin::Bytes(b);
        self
    }

    /// Feeds `template` as JSON with each secret filled in at its JSON pointer, which must name
    /// a string already in the template. The secrets must be text.
    pub fn stdin_json(
        mut self,
        mut template: serde_json::Value,
        fills: &[(&str, &Secret)],
    ) -> Result<Cmd> {
        for (pointer, secret) in fills {
            let text = std::str::from_utf8(secret.bytes())
                .map_err(|_| Error::failure("a secret filled into a template is not text"))?;
            match template.pointer_mut(pointer) {
                Some(slot @ serde_json::Value::String(_)) => *slot = text.into(),
                _ => {
                    return Err(Error::failure(format!(
                        "the template has no text at {pointer}"
                    )));
                }
            }
        }
        self.stdin = Stdin::Template(Secret(serde_json::to_vec(&template)?));
        Ok(self)
    }

    /// Feeds the secret as one line: its bytes and a newline.
    pub fn stdin_secret(mut self, s: Secret) -> Cmd {
        self.stdin = Stdin::Secret(s);
        self
    }

    /// Names the OpenTofu workspace for the child (and the `tofu` it starts), through
    /// `TF_WORKSPACE`. The Mac runner only: a server never runs OpenTofu.
    pub fn workspace(mut self, label: &WorkspaceLabel) -> Cmd {
        self.workspace = Some(label.as_str().to_owned());
        self
    }

    /// Gives a `tofu` child one environment variable whose value is a secret: the Mac runner
    /// only, and only a name the program is meant to read. The error names the variable, never
    /// the value.
    pub fn env_secret(mut self, name: &str, value: &Secret) -> Result<Cmd> {
        let well_formed = name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if self.program != Program::Tofu
            || !well_formed
            || !TOFU_GIVEN.iter().any(|prefix| name.starts_with(prefix))
        {
            return Err(Error::failure(format!(
                "{name} is not an environment variable {} takes",
                self.program.name()
            )));
        }
        self.env.push((name.to_owned(), Secret(value.0.clone())));
        Ok(self)
    }

    /// Points `ssh-add` at drydock's own agent by its socket. The Mac runner only; the owner's
    /// agent is never reached.
    pub fn agent(mut self, socket: &Path) -> Result<Cmd> {
        if self.program != Program::SshAdd {
            return Err(Error::failure(format!(
                "{} does not take an agent",
                self.program.name()
            )));
        }
        self.env.push((
            "SSH_AUTH_SOCK".to_owned(),
            Secret(socket.as_os_str().as_encoded_bytes().to_vec()),
        ));
        Ok(self)
    }

    /// Feeds a copy of the secret as one line, so one secret can be fed again.
    pub fn stdin_secret_ref(mut self, s: &Secret) -> Cmd {
        self.stdin = Stdin::Secret(Secret(s.0.clone()));
        self
    }

    /// Lets the child outlive drydock: its standard output and error go to `out` and `err`, never
    /// to a pipe a killed drydock would leave broken, and it is in a process group of its own. The
    /// files are made private and emptied, and `out` is locked with a lock the child keeps for as
    /// long as it runs, so a later run can tell with `File::try_lock` that it still does. A
    /// `run` gives their contents as its output and removes them; the files of a drydock that was
    /// killed stay.
    pub fn detached(mut self, out: PathBuf, err: PathBuf) -> Cmd {
        self.detached = Some((out, err));
        self
    }

    /// Runs the program in `dir` (git and gh find their repository from it).
    pub fn current_dir(mut self, dir: impl AsRef<Path>) -> Cmd {
        self.dir = Some(dir.as_ref().to_owned());
        self
    }

    /// Gives `op` its service-account token. Only `op` reads one, so any other program is
    /// an error.
    pub fn op_token(mut self, s: &Secret) -> Result<Cmd> {
        if self.program != Program::Op {
            return Err(Error::failure(format!(
                "{} does not take a 1Password token",
                self.program.name()
            )));
        }
        self.op_token = Some(Secret(s.0.clone()));
        Ok(self)
    }
}

#[derive(Debug)]
pub struct Output {
    pub status: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// `path` with the Nix profile's `bin` after it: `sudo` replaces root's PATH with its own,
/// which lacks that folder, and the server runs `nix` by name.
pub fn server_path(path: Option<OsString>) -> OsString {
    let nix = Path::new(NIX_BIN).parent().unwrap_or(Path::new(NIX_BIN));
    let mut path = path.filter(|p| !p.is_empty()).unwrap_or_default();
    if !path.is_empty() {
        path.push(":");
    }
    path.push(nix);
    path
}

type Lookup = Box<dyn Fn(&str) -> Option<OsString>>;

enum Side {
    // The program is looked up in its `DRYDOCK_*` variable; the child inherits the environment.
    Mac(Lookup),
    // The program is found on the child's PATH; the child's environment is built.
    Server(Lookup),
}

// How often a run with a cancel handle looks at its child and at the handle.
const POLL: Duration = Duration::from_millis(10);

fn cancelled() -> Error {
    Error::failure("cancelled")
}

fn drain<R: Read + Send + 'static>(pipe: Option<R>) -> JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        bytes
    })
}

// `wait_with_output` that looks at the handle between polls: a child still running when it is
// cancelled is killed and reaped. A child that has ended gives its output, whatever the handle;
// a grandchild that still holds its pipes then keeps this waiting, as `wait_with_output` would.
fn wait_or_kill(
    mut child: Child,
    cancel: &Cancel,
    cannot_run: impl Fn() -> Error,
) -> Result<std::process::Output> {
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if cancel.is_cancelled() => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(cancelled());
            }
            Ok(None) => thread::sleep(POLL),
            Err(_) => return Err(cannot_run()),
        }
    };
    Ok(std::process::Output {
        status,
        stdout: stdout.join().unwrap_or_default(),
        stderr: stderr.join().unwrap_or_default(),
    })
}

fn file_error(path: &Path, e: impl fmt::Display) -> Error {
    Error::failure(format!("{}: {e}", path.display()))
}

// The two files of a detached child, private and empty, with `out` locked: the file that holds
// the lock, and the child's standard output and error. They are emptied only once the lock is
// held: a child of an earlier run may still be writing to them.
fn logs(out: &Path, err: &Path) -> Result<(File, Stdio, Stdio)> {
    let open = |path: &Path| {
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .mode(0o600)
            .open(path)
            .map_err(|e| file_error(path, e))
    };
    let (out_file, err_file) = (open(out)?, open(err)?);
    match out_file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            return Err(Error::failure(format!(
                "a program of an earlier run still holds {}",
                out.display()
            )));
        }
        Err(TryLockError::Error(e)) => return Err(file_error(out, e)),
    }
    out_file.set_len(0).map_err(|e| file_error(out, e))?;
    err_file.set_len(0).map_err(|e| file_error(err, e))?;
    let stdout = Stdio::from(out_file.try_clone().map_err(|e| file_error(out, e))?);
    Ok((out_file, stdout, Stdio::from(err_file)))
}

fn read_and_remove(path: &Path) -> Result<Vec<u8>> {
    let bytes = fs::read(path).map_err(|e| file_error(path, e))?;
    let _ = fs::remove_file(path);
    Ok(bytes)
}

/// A program `Runner::hold` started. Dropping it kills and reaps the program, on every path:
/// nothing a cancel does reaches it, so it cannot be refused.
#[derive(Debug)]
pub struct Held(Child);

impl Held {
    pub fn has_ended(&mut self) -> bool {
        !matches!(self.0.try_wait(), Ok(None))
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A one-way flag shared by its clones: a runner it is attached to kills the child a `run` is
/// running and refuses the `run`s after it.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn new() -> Cancel {
        Cancel::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

pub struct Runner {
    side: Side,
    cancel: Option<Cancel>,
    shielded: AtomicBool,
}

impl Runner {
    pub fn mac() -> Runner {
        Runner::mac_with(|name| std::env::var_os(name))
    }

    /// A Mac runner that reads `DRYDOCK_*` through `lookup`, so a test sets no variable.
    pub fn mac_with(lookup: impl Fn(&str) -> Option<OsString> + 'static) -> Runner {
        Runner {
            side: Side::Mac(Box::new(lookup)),
            cancel: None,
            shielded: AtomicBool::new(false),
        }
    }

    pub fn server() -> Runner {
        Runner::server_with(|name| std::env::var_os(name))
    }

    /// A server runner that copies PATH, HOME, XDG_RUNTIME_DIR and LANG from `lookup`
    /// instead of the current process, so a test controls where programs are found. The
    /// Nix profile's `bin` always follows the PATH it is given.
    pub fn server_with(lookup: impl Fn(&str) -> Option<OsString> + 'static) -> Runner {
        Runner {
            side: Side::Server(Box::new(move |name| {
                let value = lookup(name);
                if name == "PATH" {
                    Some(server_path(value))
                } else {
                    value
                }
            })),
            cancel: None,
            shielded: AtomicBool::new(false),
        }
    }

    /// From here on, the programs this runner starts with `run` or `hold` are in a process group
    /// of their own, so the terminal's Ctrl-C, which goes to drydock's group, never reaches them:
    /// a plain command calls it once its run begins, never before, so a Ctrl-C earlier ends what
    /// drydock started along with drydock. `op` is the exception: it may talk to the terminal (sign-in,
    /// approval), which a program outside the terminal's foreground group cannot do without being
    /// stopped unseen, so a Ctrl-C during a call to it reaches it as always. For the same reason
    /// git is told never to ask on the terminal.
    pub fn shield(&self) {
        self.shielded.store(true, Ordering::SeqCst);
    }

    fn shield_from_terminal(&self, c: &Cmd, command: &mut Command) {
        if (c.detached.is_some() || self.shielded.load(Ordering::SeqCst))
            && c.program != Program::Op
        {
            command.process_group(0);
            if c.program == Program::Git {
                command.env("GIT_TERMINAL_PROMPT", "0");
            }
        }
    }

    /// The runner with `cancel` attached; its `run`, `run_secret` and `run_secret_field` obey the
    /// handle, `run_attached` does not.
    pub fn with_cancel(mut self, cancel: &Cancel) -> Runner {
        self.cancel = Some(cancel.clone());
        self
    }

    /// The program as the runner starts it: on the Mac the non-empty value of its `DRYDOCK_*`
    /// variable, else its name; on the server always its name.
    pub fn program(&self, program: Program) -> OsString {
        match &self.side {
            Side::Mac(lookup) => lookup(program.env_var())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| program.name().into()),
            Side::Server(_) => program.name().into(),
        }
    }

    /// Whether `program` is there to start: a name with a directory in it is an executable
    /// file, a bare name is one in a directory of the runner's `PATH`.
    pub fn can_start(&self, program: Program) -> bool {
        let (Side::Mac(lookup) | Side::Server(lookup)) = &self.side;
        let name = self.program(program);
        let candidates: Vec<PathBuf> = if Path::new(&name).components().count() > 1 {
            vec![name.into()]
        } else {
            lookup("PATH")
                .map(|path| {
                    std::env::split_paths(&path)
                        .map(|dir| dir.join(&name))
                        .collect()
                })
                .unwrap_or_default()
        };
        candidates.iter().any(|candidate| {
            candidate
                .metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
    }

    fn command(&self, c: &Cmd) -> Result<Command> {
        match &self.side {
            Side::Mac(lookup) => {
                // The real `op` prompts its owner, so a person must ask for it: the way
                // they start the program sets the variable, never the program or a test.
                let override_set = lookup(Program::Op.env_var()).is_some_and(|v| !v.is_empty());
                if c.program == Program::Op
                    && !override_set
                    && lookup(REAL_OP_ENV).as_deref() != Some(OsStr::new("1"))
                {
                    return Err(Error::failure(
                        "the real op is not run without DRYDOCK_REAL_OP=1",
                    ));
                }
                if c.op_token.is_some() {
                    return Err(Error::failure(
                        "the 1Password token is only given to op on the server",
                    ));
                }
                let mut command = Command::new(self.program(c.program));
                // Under `op run` the operator item is in our environment; no child needs it.
                for (name, _) in std::env::vars_os() {
                    if name.as_encoded_bytes().starts_with(b"DRYDOCK_OPERATOR_") {
                        command.env_remove(name);
                    }
                }
                if c.program == Program::Tofu {
                    for (name, _) in std::env::vars_os() {
                        let bytes = name.as_encoded_bytes();
                        if TOFU_DROPPED.iter().any(|p| bytes.starts_with(p.as_bytes())) {
                            command.env_remove(name);
                        }
                    }
                    for (name, value) in &c.env {
                        command.env(name, OsString::from_vec(value.0.clone()));
                    }
                }
                if c.program == Program::SshAdd {
                    for (name, value) in &c.env {
                        command.env(name, OsString::from_vec(value.0.clone()));
                    }
                }
                if let Some(workspace) = &c.workspace {
                    command.env(TF_WORKSPACE_ENV, workspace);
                }
                // A child given a folder finds its repository there, whatever drydock was started with.
                if c.dir.is_some() {
                    for name in REPO_ENV {
                        command.env_remove(name);
                    }
                }
                Ok(command)
            }
            Side::Server(lookup) => {
                if c.workspace.is_some() {
                    return Err(Error::failure(
                        "the workspace is only given to tofu on the Mac",
                    ));
                }
                if !c.env.is_empty() {
                    return Err(Error::failure(
                        "an environment secret is only given to tofu on the Mac",
                    ));
                }
                let mut command = Command::new(c.program.name());
                command.env_clear();
                for name in SERVER_ENV {
                    if let Some(value) = lookup(name) {
                        command.env(name, value);
                    }
                }
                if let Some(token) = &c.op_token {
                    command.env(OP_TOKEN_ENV, OsString::from_vec(token.bytes().to_vec()));
                }
                Ok(command)
            }
        }
    }

    /// Runs `c` to the end. A non-zero status is returned, not an error; a signal is -1.
    pub fn run(&self, c: Cmd) -> Result<Output> {
        let cannot_run = || Error::failure(format!("cannot run {}", c.program.name()));
        if self.cancel.as_ref().is_some_and(Cancel::is_cancelled) {
            return Err(cancelled());
        }
        let mut command = self.command(&c)?;
        // `_lock` keeps a detached child's output locked until this call ends.
        let (_lock, stdout, stderr) = match &c.detached {
            Some((out, err)) => {
                let (lock, stdout, stderr) = logs(out, err)?;
                (Some(lock), stdout, stderr)
            }
            None => (None, Stdio::piped(), Stdio::piped()),
        };
        command
            .args(&c.args)
            .stdin(match c.stdin {
                Stdin::Null => Stdio::null(),
                _ => Stdio::piped(),
            })
            .stdout(stdout)
            .stderr(stderr);
        self.shield_from_terminal(&c, &mut command);
        if let Some(dir) = &c.dir {
            command.current_dir(dir);
        }
        let mut child = command.spawn().map_err(|_| {
            // The files of a child that never started are of no use to the next run.
            if let Some((out, err)) = &c.detached {
                let _ = (fs::remove_file(out), fs::remove_file(err));
            }
            cannot_run()
        })?;

        // Written on a thread so a child that prints a lot before it reads cannot deadlock us.
        let input = match c.stdin {
            Stdin::Null => None,
            Stdin::Bytes(bytes) => Some(bytes),
            Stdin::Template(secret) => Some(secret.0),
            Stdin::Secret(mut secret) => {
                secret.0.push(b'\n');
                Some(secret.0)
            }
        };
        let writer = child.stdin.take().zip(input).map(|(mut pipe, bytes)| {
            thread::spawn(move || {
                // A child that exits without reading closes the pipe; that is its business.
                let _ = pipe.write_all(&bytes);
            })
        });
        let output = match &self.cancel {
            Some(cancel) => wait_or_kill(child, cancel, cannot_run)?,
            None => child.wait_with_output().map_err(|_| cannot_run())?,
        };
        if let Some(writer) = writer {
            let _ = writer.join();
        }
        let (stdout, stderr) = match &c.detached {
            Some((out, err)) => (read_and_remove(out)?, read_and_remove(err)?),
            None => (output.stdout, output.stderr),
        };
        Ok(Output {
            status: output.status.code().unwrap_or(-1),
            stdout,
            stderr,
        })
    }

    /// Starts `c` and keeps it running until the returned handle is dropped: its output is
    /// not kept and it takes no input. Before `shield` it stays in drydock's process group, so a
    /// signal the terminal sends to the group reaches it too.
    pub fn hold(&self, c: Cmd) -> Result<Held> {
        if self.cancel.as_ref().is_some_and(Cancel::is_cancelled) {
            return Err(cancelled());
        }
        let mut command = self.command(&c)?;
        command
            .args(&c.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        self.shield_from_terminal(&c, &mut command);
        let child = command
            .spawn()
            .map_err(|_| Error::failure(format!("cannot run {}", c.program.name())))?;
        Ok(Held(child))
    }

    /// Runs `c` on the caller's terminal (an editor) and returns its exit status, a signal
    /// being -1. It takes no standard input of its own and no secret.
    pub fn run_attached(&self, c: Cmd) -> Result<i32> {
        if !matches!(c.stdin, Stdin::Null) || c.op_token.is_some() {
            return Err(Error::failure(
                "an attached program takes no standard input",
            ));
        }
        let status = self
            .command(&c)?
            .args(&c.args)
            .status()
            .map_err(|_| Error::failure(format!("cannot run {}", c.program.name())))?;
        Ok(status.code().unwrap_or(-1))
    }

    /// Runs `c` and keeps its standard output as a `Secret`, one trailing newline dropped.
    /// The output is never returned or printed otherwise, not even in an error.
    pub fn run_secret(&self, c: Cmd) -> Result<Secret> {
        let name = c.program.name();
        let output = self.run(c)?;
        if output.status != 0 {
            return Err(Error::failure(format!(
                "{name} exited with status {}",
                output.status
            )));
        }
        let mut value = output.stdout;
        if value.last() == Some(&b'\n') {
            value.pop();
        }
        if value.is_empty() {
            return Err(Error::failure(format!("{name} printed no value")));
        }
        Ok(Secret(value))
    }

    /// Runs `c`, reads its standard output as JSON and keeps the string field `field` of
    /// the top-level object as a `Secret`. It must be a token. No error repeats the output.
    pub fn run_secret_field(&self, c: Cmd, field: &str) -> Result<Secret> {
        let name = c.program.name();
        let output = self.run(c)?;
        if output.status != 0 {
            return Err(Error::failure(format!(
                "{name} exited with status {}",
                output.status
            )));
        }
        let answer: serde_json::Value = serde_json::from_slice(&output.stdout)
            .map_err(|_| Error::failure(format!("{name} did not print JSON")))?;
        let value = answer
            .get(field)
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| Error::failure(format!("{name}'s answer has no text field {field}")))?;
        Secret::token(value.to_owned())
            .map_err(|_| Error::failure(format!("{name}'s field {field} is not a token")))
    }
}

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

remote_args!(CommitSha, AppName, CloudflareHash);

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

/// The remote text that replaces the stage of the commit; `STAGE_SCRIPT` has no single
/// quote, so it survives the remote shell's quoting unchanged.
pub fn stage_cmd(commit: &CommitSha) -> RemoteCmd {
    RemoteCmd::literal(concat!("sudo sh -c '", stage_script!(), "' sh")).arg(commit)
}

pub fn build_cmd() -> RemoteCmd {
    RemoteCmd::literal(concat!("sudo sh -c '", build_script!(), "'"))
}

pub fn plan_cmd() -> RemoteCmd {
    RemoteCmd::literal(
        "sudo /var/lib/drydock/stage/result/bin/drydock-server plan --stage /var/lib/drydock/stage",
    )
}

pub fn apply_cmd() -> RemoteCmd {
    RemoteCmd::literal(
        "sudo /var/lib/drydock/stage/result/bin/drydock-server apply --stage /var/lib/drydock/stage",
    )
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

/// The remote text that deletes a retired app's account and home.
pub fn purge_cmd(app: &AppName) -> RemoteCmd {
    RemoteCmd::literal("sudo /var/lib/drydock/stage/result/bin/drydock-server purge").arg(app)
}

#[derive(Debug, Clone)]
pub struct SshTarget {
    pub admin: AdminUser,
    pub host: HostAddress,
}

// `-T` keeps ssh off a terminal whatever the owner's config forces: on one, the token sent on
// stdin would be echoed into the output.
pub fn ssh(target: &SshTarget, cmd: &RemoteCmd) -> Cmd {
    Cmd::new(Program::Ssh)
        .args(["-T", "-o", "BatchMode=yes", "-o", "ConnectTimeout=15", "--"])
        .arg(format!("{}@{}", target.admin, target.host))
        .arg(cmd.as_str())
}
