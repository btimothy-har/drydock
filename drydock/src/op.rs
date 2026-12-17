//! The one place that runs 1Password's command line. A credential reaches `op` only on its
//! standard input: arguments are the fixed words of each call and the names a caller gives.

pub mod server;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use drydock_core::error::{Error, Result};
use drydock_core::process::{Cancel, Cmd, Output, Program, Runner, Secret};
use serde_json::{Value, json};

const TIMEOUT: &str = "authorization timeout";

pub const OPERATOR_VAULT: &str = "drydock";
pub const OPERATOR_ITEM: &str = "drydock operator";
pub const FILE_KEY: &str = "file key";
/// The item that holds the admin login key. 1Password makes the key (`op` cannot import one),
/// and its SSH agent offers it to the person's own ssh.
pub const SSH_KEY_ITEM: &str = "drydock admin key";
/// The labels the admin key pair answers to, as the engine asks for them. An operator item made
/// before the SSH Key item holds them as fields of its own.
pub const ADMIN_KEY: &str = "admin key";
pub const ADMIN_PUBLIC_KEY: &str = "admin public key";

/// Words added to `item create --vault V` so that `op` reads the template from standard
/// input. None while a piped template is assumed to work; `["--template", "-"]` is the
/// fallback if the real `op` needs it.
pub const STDIN_TEMPLATE_FLAGS: &[&str] = &[];
pub const OPERATOR_FIELDS: [&str; 5] = [
    FILE_KEY,
    "state passphrase",
    "vultr api key",
    "tailscale client id",
    "tailscale client secret",
];

/// How the program gets what it needs from 1Password, chosen by `DRYDOCK_OP_MODE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpMode {
    /// Child `op` calls, the operator item read by one of them.
    Child,
    /// Started under `op run`: the operator item arrives in the environment.
    Run,
    /// As `Run`, and plans trust the files' names instead of listing vaults.
    Writes,
}

impl OpMode {
    pub fn parse(setting: Option<&str>) -> Result<OpMode> {
        match setting {
            None | Some("child") => Ok(OpMode::Child),
            Some("run") => Ok(OpMode::Run),
            Some("writes") => Ok(OpMode::Writes),
            Some(other) => Err(Error::usage(format!(
                "DRYDOCK_OP_MODE must be child, run or writes, not \"{other}\""
            ))),
        }
    }
}

pub struct Wait {
    pub window: Duration,
    pub pause: Duration,
}

impl Default for Wait {
    fn default() -> Wait {
        Wait {
            window: Duration::from_secs(60),
            pause: Duration::from_secs(1),
        }
    }
}

/// The fields of a 1Password item that have a value, by label.
pub struct Item {
    fields: BTreeMap<String, Secret>,
    // The fields typed `STRING` (not hidden in 1Password), also as text: values that are names, not secrets.
    text: BTreeMap<String, String>,
    // The admin key pair of the SSH Key item, private half first. It answers for the two admin
    // labels over the item's own fields, and is set through `&Item` so that a run which makes
    // the SSH Key item can go on with it.
    admin: OnceLock<(Secret, Secret)>,
    // Set once `make_ssh_key_item` has made the SSH Key item for this item.
    made: OnceLock<()>,
}

impl Item {
    fn from_op(stdout: &[u8]) -> Result<Item> {
        let answer: Value = serde_json::from_slice(stdout)
            .map_err(|_| Error::failure("op item get did not print an item"))?;
        let mut fields = BTreeMap::new();
        let mut text = BTreeMap::new();
        for field in answer["fields"].as_array().into_iter().flatten() {
            let (Some(label), Some(value)) = (field["label"].as_str(), field["value"].as_str())
            else {
                continue;
            };
            let Ok(secret) = Secret::text(value.to_owned()) else {
                continue;
            };
            // The item keeps old file keys after a rotation: which one is meant must not be a guess.
            if fields.insert(label.to_owned(), secret).is_some() {
                return Err(Error::failure(format!(
                    "the item has two fields named \"{label}\""
                )));
            }
            if field["type"].as_str() == Some("STRING") {
                text.insert(label.to_owned(), value.to_owned());
            }
        }
        Ok(Item {
            fields,
            text,
            admin: OnceLock::new(),
            made: OnceLock::new(),
        })
    }

    // As `op run` passes it in, one variable per field; without the file key there is no item.
    fn from_env(env: &Lookup) -> Option<Item> {
        let fields: BTreeMap<String, Secret> = OPERATOR_FIELDS
            .iter()
            .chain(&[ADMIN_KEY, ADMIN_PUBLIC_KEY])
            .filter_map(|label| {
                let name = format!("DRYDOCK_OPERATOR_{}", label.to_uppercase().replace(' ', "_"));
                let value = env(&name)?.into_string().ok()?;
                Some(((*label).to_owned(), Secret::text(value).ok()?))
            })
            .collect();
        fields.contains_key(FILE_KEY).then_some(Item {
            fields,
            text: BTreeMap::new(),
            admin: OnceLock::new(),
            made: OnceLock::new(),
        })
    }

    pub fn field(&self, label: &str) -> Result<&Secret> {
        let admin = self.admin.get();
        let held = match label {
            ADMIN_KEY => admin.map(|(private, _)| private),
            ADMIN_PUBLIC_KEY => admin.map(|(_, public)| public),
            _ => None,
        };
        held.or_else(|| self.fields.get(label)).ok_or_else(|| {
            if matches!(label, ADMIN_KEY | ADMIN_PUBLIC_KEY) {
                Error::failure(format!(
                    "the item \"{SSH_KEY_ITEM}\" in vault {OPERATOR_VAULT} is missing: restore it in \
                     1Password (servers made with its key accept only that key), or, when no server \
                     was made, make it as an SSH Key item with an ed25519 key; then run this again"
                ))
            } else {
                Error::failure(format!("the item has no field \"{label}\""))
            }
        })
    }

    /// The text of a field that 1Password does not hide (type `STRING`).
    pub fn text(&self, label: &str) -> Result<&str> {
        self.text
            .get(label)
            .map(String::as_str)
            .ok_or_else(|| Error::failure(format!("the item has no field \"{label}\"")))
    }

    /// A field's value, moved out of the item.
    pub fn into_field(mut self, label: &str) -> Result<Secret> {
        self.fields
            .remove(label)
            .ok_or_else(|| Error::failure(format!("the item has no field \"{label}\"")))
    }

    /// The `age` identity that opens the encrypted files.
    pub fn file_key(&self) -> Result<&Secret> {
        self.field(FILE_KEY)
    }
}

pub struct Field<'a> {
    pub label: &'a str,
    pub value: Option<&'a Secret>,
}

type Lookup = Box<dyn Fn(&str) -> Option<OsString>>;

// 1Password approves a terminal session and lets the approval lapse after ten idle minutes.
const APPROVAL_LAPSE: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
struct Sitting {
    calls: u32,
    approvals: u32,
    last: Option<Instant>,
}

/// The approvals the `op` calls of one terminal session are expected to have asked of the
/// person: the first call, and each call that follows more than ten idle minutes. The program
/// cannot see a prompt, so this is an estimate; the end sitting compares it with the prompts
/// that were counted. Clones share the count.
#[derive(Clone, Default)]
pub struct Approvals(Arc<Mutex<Sitting>>);

impl Approvals {
    fn sitting(&self) -> MutexGuard<'_, Sitting> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // A call, not a repeat of one that no one had answered.
    fn began(&self, now: Instant) {
        let mut sitting = self.sitting();
        let lapsed = sitting
            .last
            .is_none_or(|last| now.saturating_duration_since(last) > APPROVAL_LAPSE);
        sitting.approvals += u32::from(lapsed);
        sitting.last = Some(now);
    }

    fn ran(&self) {
        self.sitting().calls += 1;
    }

    pub fn expected(&self) -> u32 {
        self.sitting().approvals
    }

    /// The `op` processes started, repeats included.
    pub fn calls(&self) -> u32 {
        self.sitting().calls
    }

    /// The line that says it, or none when `op` was never run.
    pub fn line(&self) -> Option<String> {
        let sitting = self.sitting();
        let noun = if sitting.calls == 1 { "call" } else { "calls" };
        (sitting.calls > 0).then(|| {
            format!(
                "1Password approvals expected: {} ({} op {noun})",
                sitting.approvals, sitting.calls
            )
        })
    }
}

pub struct OpClient {
    runner: Runner,
    mode: OpMode,
    wait: Wait,
    env: Lookup,
    now: Box<dyn Fn() -> Instant>,
    approvals: Approvals,
}

// `args` start with the noun and verb, which name the call in an error.
fn succeeded(args: &[&str], out: Output) -> Result<Output> {
    if out.status == 0 {
        return Ok(out);
    }
    let name = format!("op {} {}", args[0], args[1]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    Err(Error::failure(
        match stderr.lines().map(str::trim).find(|l| !l.is_empty()) {
            Some(line) => format!("{name} failed: {line}"),
            None => format!("{name} failed with status {}", out.status),
        },
    ))
}

// What `op` says when the item, or the vault `drydock` that holds it, is missing. Both mean the
// first start; the wordings are unverified until `op` has been run for real.
fn not_there(stderr: &[u8]) -> bool {
    let stderr = String::from_utf8_lossy(stderr);
    ["isn't an item", "isn't a vault"]
        .iter()
        .any(|text| stderr.contains(text))
}

// The titles of `op item list --format json`: never a value.
fn titles_of(stdout: &[u8]) -> Result<Vec<String>> {
    let not_a_list = || Error::failure("op item list did not print a list of items");
    let list: Vec<Value> = serde_json::from_slice(stdout).map_err(|_| not_a_list())?;
    list.iter()
        .map(|item| item["title"].as_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(not_a_list)
}

impl OpClient {
    /// The client of the real program: `op` on this Mac, the mode from `DRYDOCK_OP_MODE`, the
    /// real environment.
    pub fn from_environment() -> Result<OpClient> {
        let setting = std::env::var_os("DRYDOCK_OP_MODE").map(|v| v.to_string_lossy().into_owned());
        Ok(OpClient::new(
            Runner::mac(),
            OpMode::parse(setting.as_deref())?,
            Wait::default(),
            |name| std::env::var_os(name),
        ))
    }

    pub fn new(
        runner: Runner,
        mode: OpMode,
        wait: Wait,
        env: impl Fn(&str) -> Option<OsString> + 'static,
    ) -> OpClient {
        OpClient {
            runner,
            mode,
            wait,
            env: Box::new(env),
            now: Box::new(Instant::now),
            approvals: Approvals::default(),
        }
    }

    /// Reads the time from `now` instead of the system clock, so a test steps the wait itself.
    pub fn with_clock(mut self, now: impl Fn() -> Instant + 'static) -> OpClient {
        self.now = Box::new(now);
        self
    }

    /// The client whose every `op` run obeys `cancel`.
    pub fn with_cancel(mut self, cancel: &Cancel) -> OpClient {
        self.runner = self.runner.with_cancel(cancel);
        self
    }

    fn call(&self, args: &[&str], waiting: &mut dyn FnMut(Duration)) -> Result<Output> {
        self.call_with(&|| Ok(Cmd::new(Program::Op).args(args)), waiting)
    }

    // A prompt nobody has answered makes `op` fail with "authorization timeout" after about
    // ten seconds; the call is made again until `wait.window` has passed.
    fn call_with(
        &self,
        cmd: &dyn Fn() -> Result<Cmd>,
        waiting: &mut dyn FnMut(Duration),
    ) -> Result<Output> {
        let started = (self.now)();
        self.approvals.began(started);
        loop {
            self.approvals.ran();
            let out = self.runner.run(cmd()?)?;
            if out.status == 0 || !String::from_utf8_lossy(&out.stderr).contains(TIMEOUT) {
                return Ok(out);
            }
            let spent = (self.now)() - started;
            if spent >= self.wait.window {
                return Err(Error::failure(format!(
                    "1Password did not approve this Mac in {} seconds; with several 1Password accounts, set OP_ACCOUNT in your shell",
                    self.wait.window.as_secs()
                )));
            }
            waiting(self.wait.window - spent);
            thread::sleep(self.wait.pause);
        }
    }

    fn checked(&self, args: &[&str]) -> Result<Output> {
        let out = self.call(args, &mut |_| {})?;
        succeeded(args, out)
    }

    // What `op item get` printed for the item; none when `op` says the item or the vault is not
    // there. `op`'s wording matters here and in `vault_exists`: any other text is an error,
    // never "no item" or "no vault".
    fn get_item(&self, title: &str, waiting: &mut dyn FnMut(Duration)) -> Result<Option<Vec<u8>>> {
        let args = [
            "item",
            "get",
            title,
            "--vault",
            OPERATOR_VAULT,
            "--format",
            "json",
        ];
        let out = self.call(&args, waiting)?;
        if out.status != 0 && not_there(&out.stderr) {
            return Ok(None);
        }
        Ok(Some(succeeded(&args, out)?.stdout))
    }

    fn read_item(&self, title: &str, waiting: &mut dyn FnMut(Duration)) -> Result<Option<Item>> {
        let stdout = self.get_item(title, waiting)?;
        stdout.map(|stdout| Item::from_op(&stdout)).transpose()
    }

    // The key pair of the SSH Key item: the private key in its OpenSSH form when `op` gives it
    // (`ssh-add` reads no other of the forms 1Password keeps), else its plain value. The shape
    // is the documented one and unseen against the real `op`: this is the one place that knows it.
    fn read_ssh_key(&self) -> Result<Option<(Secret, Secret)>> {
        let Some(stdout) = self.get_item(SSH_KEY_ITEM, &mut |_| {})? else {
            return Ok(None);
        };
        let answer: Value = serde_json::from_slice(&stdout)
            .map_err(|_| Error::failure("op item get did not print an item"))?;
        let field = |label: &str| {
            answer["fields"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|field| field["label"] == label)
        };
        let secret = |text: Option<&str>| text.and_then(|text| Secret::text(text.to_owned()).ok());
        let private = field("private key").and_then(|field| {
            secret(
                field["ssh_formats"]["openssh"]["value"]
                    .as_str()
                    .or(field["value"].as_str()),
            )
        });
        let public = field("public key").and_then(|field| secret(field["value"].as_str()));
        private.zip(public).map(Some).ok_or_else(|| {
            Error::failure(format!(
                "the item \"{SSH_KEY_ITEM}\" has no private key and public key"
            ))
        })
    }

    // Reads the SSH Key item into `item`, when there is one: the admin key pair then answers
    // from it. An operator item made before has the pair as fields of its own and keeps them
    // while there is none.
    fn adopt_admin_key(&self, item: &Item) -> Result<()> {
        if let Some(pair) = self.read_ssh_key()? {
            let _ = item.admin.set(pair);
        }
        Ok(())
    }

    /// The operator item: one call in `Child` mode, then one for the SSH Key item that holds
    /// the admin key, the environment otherwise. `None` before the first start. `waiting` is
    /// told the time left before each repeat of a call that no one has approved yet.
    pub fn operator_item(&self, mut waiting: impl FnMut(Duration)) -> Result<Option<Item>> {
        match self.mode {
            OpMode::Child => {
                let item = self.read_item(OPERATOR_ITEM, &mut waiting)?;
                if let Some(item) = &item {
                    self.adopt_admin_key(item)?;
                }
                Ok(item)
            }
            OpMode::Run | OpMode::Writes => Ok(Item::from_env(&self.env)),
        }
    }

    /// Whether `item` holds an admin key of its own with no SSH Key item behind it, and this
    /// client could make one: only a child run can, since under `op run` the environment is
    /// the item's only word. An item with no key of its own and no SSH Key item has lost it,
    /// which no step can make good before a plan has the public key.
    pub fn can_bring_over_admin_key(&self, item: &Item) -> bool {
        self.mode == OpMode::Child
            && item.admin.get().is_none()
            && item.fields.contains_key(ADMIN_KEY)
    }

    /// Reads the SSH Key item into `item`, making it first when there is none (1Password
    /// generates the key, so no key passes through the program). One that is there is read,
    /// not made again: two items of one title make every read of the operator item fail.
    pub fn make_ssh_key_item(&self, item: &Item) -> Result<()> {
        self.adopt_admin_key(item)?;
        // A retry after a failed read-back must not create again: `made` says it was made.
        if item.admin.get().is_none() && item.made.get().is_none() {
            self.create_ssh_key_item()?;
            let _ = item.made.set(());
            self.adopt_admin_key(item)?;
        }
        if item.admin.get().is_none() {
            return Err(Error::failure(format!(
                "op made the item \"{SSH_KEY_ITEM}\" but cannot read it back"
            )));
        }
        Ok(())
    }

    /// The SSH Key item without reading it back, for the first start, which has no item yet.
    pub fn create_ssh_key_item(&self) -> Result<()> {
        self.checked(&[
            "item",
            "create",
            "--category",
            "ssh",
            "--title",
            SSH_KEY_ITEM,
            "--vault",
            OPERATOR_VAULT,
            "--ssh-generate-key",
            "ed25519",
        ])
        .map(drop)
    }

    pub fn item(&self, title: &str) -> Result<Option<Item>> {
        self.read_item(title, &mut |_| {})
    }

    /// The titles in a vault, never their values. `None` when the mode trusts the files' names.
    pub fn items(&self, vault: &str) -> Result<Option<Vec<String>>> {
        if self.mode == OpMode::Writes {
            return Ok(None);
        }
        let out = self.checked(&["item", "list", "--vault", vault, "--format", "json"])?;
        titles_of(&out.stdout).map(Some)
    }

    /// Whether the vault is there. It comes before a write, so no mode skips the call.
    pub fn vault_exists(&self, name: &str) -> Result<bool> {
        let args = ["vault", "get", name, "--format", "json"];
        let out = self.call(&args, &mut |_| {})?;
        if out.status != 0 && not_there(&out.stderr) {
            return Ok(false);
        }
        succeeded(&args, out).map(|_| true)
    }

    pub fn create_vault(&self, name: &str) -> Result<()> {
        self.checked(&["vault", "create", name]).map(drop)
    }

    /// A service account that reads one vault. Its token is shown once, so it is the answer.
    pub fn create_service_account(&self, name: &str, vault: &str) -> Result<Secret> {
        let read_items = format!("{vault}:read_items");
        let out = self.checked(&[
            "service-account",
            "create",
            name,
            "--vault",
            &read_items,
            "--raw",
        ])?;
        String::from_utf8(out.stdout)
            .ok()
            .and_then(|text| Secret::text(text.trim_end().to_owned()).ok())
            .ok_or_else(|| Error::failure("op service-account create printed no token"))
    }

    /// A secure note with one hidden field per entry; a field with no value is made empty, for
    /// its owner to fill in 1Password's own app. The values go in the template on standard
    /// input, never in an argument.
    pub fn create_item(&self, vault: &str, title: &str, fields: &[Field]) -> Result<()> {
        self.create_item_with_text(vault, title, fields, &[])
    }

    /// As `create_item`, with plain (not hidden) text fields after the hidden ones: values
    /// that are names, which `Item::text` reads back.
    pub fn create_item_with_text(
        &self,
        vault: &str,
        title: &str,
        fields: &[Field],
        text: &[(&str, &str)],
    ) -> Result<()> {
        let args = ["item", "create", "--vault", vault];
        let hidden = fields
            .iter()
            .map(|f| json!({"label": f.label, "type": "CONCEALED", "value": ""}));
        let plain = text
            .iter()
            .map(|(label, value)| json!({"label": label, "type": "STRING", "value": value}));
        let template = json!({
            "title": title,
            "category": "SECURE_NOTE",
            "fields": hidden.chain(plain).collect::<Vec<_>>(),
        });
        let places: Vec<(String, &Secret)> = fields
            .iter()
            .enumerate()
            .filter_map(|(i, f)| Some((format!("/fields/{i}/value"), f.value?)))
            .collect();
        let fills: Vec<(&str, &Secret)> = places.iter().map(|(p, s)| (p.as_str(), *s)).collect();
        let cmd = || {
            Cmd::new(Program::Op)
                .args(args)
                .args(STDIN_TEMPLATE_FLAGS)
                .stdin_json(template.clone(), &fills)
        };
        let out = self.call_with(&cmd, &mut |_| {})?;
        succeeded(&args, out).map(drop)
    }

    pub fn delete_item(&self, vault: &str, title: &str) -> Result<()> {
        self.checked(&["item", "delete", title, "--vault", vault])
            .map(drop)
    }

    pub fn delete_vault(&self, name: &str) -> Result<()> {
        self.checked(&["vault", "delete", name]).map(drop)
    }

    /// The `op` processes started so far, repeats included.
    pub fn calls(&self) -> u32 {
        self.approvals.calls()
    }

    /// What this client's calls are expected to have asked of the person.
    pub fn approvals(&self) -> &Approvals {
        &self.approvals
    }

    /// Counts into `approvals`, which other clients of the same terminal session share.
    pub fn with_approvals(mut self, approvals: &Approvals) -> OpClient {
        self.approvals = approvals.clone();
        self
    }
}
