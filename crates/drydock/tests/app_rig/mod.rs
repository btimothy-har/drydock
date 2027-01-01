//! What a test of an app action stands on besides the engine rig: `orchard` with a row in the
//! store and a recorded host key, a stand-in `ssh` that is a server running this program's code,
//! and the vault stand-in behind a log and the faults a test arms. A test file declares
//! `mod common; mod support; mod engine_rig; mod app_rig;`.
//!
//! Every call of `op`, `ssh` and `ssh-add` is a line of `calls` (`op list`, `ssh probe`, ...).
//! Knobs are files beside the stand-ins (`World::set`):
//! - `user`: what the server holds of the app `tally`, `none`, `active`, `retired` or `purged`;
//! - `built` and `staged`: the build the server holds, which a probe answers;
//! - `outcome`: what the server's program prints for a plan or an apply, `apply-outcome` for
//!   an apply alone, `server-fails` the step an apply says failed, `purge-says` what a purge
//!   prints;
//! - `fail-<kind>` and `err-<kind>`: the exit status and the standard error of an `ssh` call of
//!   that kind (`probe`, `stage`, `build`, `plan`, `apply`, `purge`, `stop`, `marker`,
//!   `toolchain`);
//! - `environments`: the person's 1Password Environments; `env-list-says` is
//!   printed in place of their list, `env-create-says` in place of the one made (empty: the call
//!   fails);
//! - `server-token`: the token the server keeps for an app; `refresh-says` and `refresh-exit`
//!   what a read of the secrets prints and exits with, `secret-names` the names loaded;
//! - `marker`: the toolchain marker the server holds, which a switch that ends well writes;
//! - `fail-op-<kind>`: the number of `op` calls of the kind (`list`, `get`, `create`, `edit`,
//!   `delete`) to let pass, then the text the next fails with (see `Apps::arm`).
#![allow(dead_code)]

pub mod switching;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::{Account, Plan, Step, Verb};
use drydock::engine::{Action, Engine, Service};
use drydock::model::{App, SeenVolume, ServerFile, VolumeFile};
use drydock::op::OpClient;
use drydock::server_tree;
use drydock::store::{StateFile, VolumeWrite, Want, Write};
use drydock_core::error::Error;
use drydock_core::types::{AppName, Hostname, Port, ServiceName, VolumeName};

use crate::engine_rig::{World, orchard_name, state_text};
use crate::support::server;

pub const KEY_TITLE: &str = "login key orchard tally";

/// What an add or a purge says of an item of that title that the owner made.
pub const NOT_DRYDOCKS: &str = "the item \"login key orchard tally\" in 1Password is not drydock's: rename or delete it, then run this again";

/// The row of a server that has to be built first: it never ran, or it holds another build.
pub const INSTALL: &str = "drydock-server";

/// What a purge tells of an account of the app's name that the server has no record of.
pub const LEFT_ALONE: &str = "left alone: app-tally is an account the server has no record of";

// The vault stand-in (`op-vault`, the engine rig's stand-in under another name) behind the log of its calls and the
// faults a test arms. A failed `create` still makes its item, as `op` does when its answer is
// lost; the other kinds fail instead of acting. The stand-in reads ids from standard input
// only, so `item get` of an id or a title, as the real `op` takes it, is turned into the id of the one
// item it names.
const OP: &str = r#"#!/bin/sh
d=${0%/*}
case "$1 $2" in
"item list") kind=list ;;
"item get") kind=get ;;
"item create") kind=create ;;
"item edit") kind=edit ;;
"item delete") kind=delete ;;
"environment list") kind=env-list ;;
"environment create") kind=env-create ;;
*) kind=other ;;
esac
echo "op $kind" >>"$d/calls"
knob=$d/fail-op-$kind
if [ -e "$knob" ]; then
    skip=$(sed -n 1p "$knob")
    if [ "$skip" -gt 0 ]; then
        { echo $((skip - 1)); sed -n '2,$p' "$knob"; } >"$knob.next" && mv "$knob.next" "$knob"
    else
        [ "$kind" = create ] && sh "$d/op-vault" "$@" >/dev/null
        sed -n '2,$p' "$knob" >&2
        exit 1
    fi
fi
# The person's Environments, an id and a name to a line. A failed create still makes its own.
case $kind in env-*) echo "$*" >>"$d/env-args" ;; esac
if [ "$kind" = env-list ]; then
    [ ! -e "$d/env-list-says" ] || { cat "$d/env-list-says"; exit 0; }
    sed 's/\([^ ]*\) \(.*\)/{"id":"\1","name":"\2","version":1}/' "$d/environments" 2>/dev/null |
        paste -sd, - | sed 's/^\(..*\)$/[\1]/'
    exit 0
fi
if [ "$kind" = env-create ]; then
    made="env$(cat "$d/environments" 2>/dev/null | wc -l | tr -d ' ')new"
    echo "$made $3" >>"$d/environments"
    [ ! -e "$d/env-create-says" ] || { cat "$d/env-create-says"; exit "$(test -s "$d/env-create-says"; echo $?)"; }
    printf '{"id":"%s","name":"%s","version":1}\n' "$made" "$3"
    exit 0
fi
if [ "$kind" = get ] && [ "$3" != - ]; then
    ids=$(for dir in "$d"/vault/*/; do
        if [ "$(cat "$dir/title" 2>/dev/null)" = "$3" ] || [ "$(basename "$dir")" = "$3" ]; then basename "$dir"; fi
    done)
    # A lookup that is answered here never reaches the stand-in, which counts the calls, so the
    # call is counted here as the real `op` has had it.
    if [ -z "$ids" ] || [ "$(echo "$ids" | wc -l)" -ne 1 ]; then
        echo $(( $(cat "$d/count" 2>/dev/null || echo 0) + 1 )) >"$d/count"
        [ -n "$ids" ] || { echo "[ERROR] \"$3\" isn't an item in the \"drydock\" vault" >&2; exit 1; }
        echo "[ERROR] More than one item matches \"$3\"" >&2; exit 1
    fi
    shift 3
    printf '{"id":"%s"}' "$ids" | sh "$d/op-vault" item get - "$@"
    exit $?
fi
exec sh "$d/op-vault" "$@"
"#;

// A server as an app action talks to it, by the last word of the remote text: the probe answers
// the staged name once a build followed the stage; the program answers from the user it holds
// for the app `tally` and the request it is given, and an apply changes that user. admin's lists
// file is `server-lists`, and the switch keeps its tree's values in `server-values`; the marker's
// read prints the file, else those values once a switch ended well, as a server does.
const SSH: &str = r#"#!/bin/sh
d=${0%/*}
for a; do case $a in -oIdentityAgent=*) agent=${a#-oIdentityAgent=} ;; esac; last=$a; done
case $last in
  *"toolchain.sh"*) kind=toolchain ;;
  *"toolchain.json.new"*) kind=lists ;;
  *"toolchain.applied"*) kind=marker ;;
  *"cat /var/lib/drydock/stage/COMMIT"*) kind=probe ;;
  *"tar -x"*) kind=stage ;;
  *"build --cores"*) kind=build ;;
  *"drydock-server plan"*) kind=plan ;;
  *"drydock-server apply"*) kind=apply ;;
  *"drydock-server purge"*) kind=purge ;;
  *"drydock-server stop-tunnel"*) kind=stop ;;
  *"secrets refresh"*) kind=refresh ;;
  *"secrets.env"*) kind=names ;;
  *"drydock-server move"*) kind=move ;;
  *"drydock-server system"*|*"systemctl reboot"*|*boot_id*) kind=system ;;
  *) kind=other ;;
esac
echo "ssh $kind" >>"$d/calls"
echo "$agent" >>"$d/ssh-agents"
echo "$*" >>"$d/ssh-args"
cat >"$d/stdin.$kind"
if [ -e "$d/fail-$kind" ]; then cat "$d/err-$kind" >&2; exit "$(cat "$d/fail-$kind")"; fi
if [ -e "$d/says-$kind" ]; then cat "$d/says-$kind" >&2; fi
[ "$kind" = apply ] && touch "$d/server-applied"
if [ "$kind" = probe ] && [ -e "$d/offline-after-apply" ] && [ -e "$d/server-applied" ]; then exit 255; fi
user=$(cat "$d/user" 2>/dev/null || echo none)
case $kind in
probe) if [ -e "$d/built" ]; then cat "$d/staged"; else exit 1; fi ;;
stage) rm -f "$d/built"; echo "${last##* }" >"$d/staged" ;;
build) touch "$d/built" ;;
plan|apply)
    steps=; next=$user
    if grep -q '"tally":{' "$d/stdin.$kind"; then
        did=created; [ "$user" = active ] && did=unchanged
        steps="{\"step\":\"user\",\"app\":\"tally\",\"did\":\"$did\"},{\"step\":\"login\",\"app\":\"tally\",\"did\":\"$did\"}"
        next=active
    elif [ "$user" = active ]; then
        steps='{"step":"user","app":"tally","did":"removed"}'
        next=retired
    fi
    # The one app with an Environment whose token this server keeps, in `server-token`.
    if grep -q '"environment":"' "$d/stdin.$kind"; then
        token=$(sed -n 's/.*"environment_token":"\([^"]*\)".*/\1/p' "$d/stdin.$kind")
        held=$(cat "$d/server-token" 2>/dev/null)
        did=; [ -n "$held" ] || did=created
        [ -z "$held" ] || [ -z "$token" ] || [ "$held" = "$token" ] || did=changed
        [ -z "$did" ] || steps="$steps${steps:+,}{\"step\":\"app-token\",\"app\":\"tally\",\"did\":\"$did\"}"
        [ "$kind" = plan ] || [ -z "$token" ] || [ -e "$d/server-fails" ] || printf %s "$token" >"$d/server-token"
    fi
    # The login key of `tally`, for a server that a test gave one.
    if [ -e "$d/server-key" ]; then
        key=$(sed -n 's/.*"tally":{"login_key":"\([^"]*\)".*/\1/p' "$d/stdin.$kind")
        if [ -n "$key" ] && [ "$key" != "$(cat "$d/server-key")" ]; then
            steps="$steps${steps:+,}{\"step\":\"key\",\"app\":\"tally\",\"did\":\"changed\"}"
            [ "$kind" = plan ] || [ -e "$d/server-fails" ] || printf %s "$key" >"$d/server-key"
        fi
    fi
    if [ "$kind" = apply ] && [ -e "$d/server-fails" ]; then
        printf '{"version":1,"steps":[],"notes":[],"failed":{"step":"%s","app":"tally","message":"useradd failed"}}\n' "$(cat "$d/server-fails")"
        exit 0
    fi
    [ "$kind" = apply ] && echo "$next" >"$d/user"
    if [ "$kind" = apply ] && [ -e "$d/apply-outcome" ]; then cat "$d/apply-outcome"
    elif [ -e "$d/outcome" ]; then cat "$d/outcome"
    else printf '{"version":1,"steps":[%s],"notes":[],"failed":null}\n' "$steps"; fi ;;
purge) [ "$user" = retired ] && echo purged >"$d/user"; cat "$d/purge-says" 2>/dev/null ;;
stop) echo "tunnel stopped" ;;
refresh) cat "$d/refresh-says" 2>/dev/null || echo "drydock-secrets: tally: written"
    exit "$(cat "$d/refresh-exit" 2>/dev/null || echo 0)" ;;
names) cat "$d/secret-names" 2>/dev/null ;;
move) exec sh "$d/ssh-move" "$last" ;;
system) exec sh "$d/ssh-system" "$last" ;;
lists) cp "$d/stdin.lists" "$d/server-lists" ;;
marker)
    if [ -e "$d/server-lists" ]; then f=$d/server-lists; s=file
    elif [ -e "$d/marker" ] && [ -e "$d/server-values" ]; then f=$d/server-values; s=tree
    else f=/dev/null; s=none; fi
    echo "$s $(wc -c <"$f" | tr -d ' ')"; cat "$f"
    cat "$d/marker" 2>/dev/null && cat "$d/held-lock" 2>/dev/null ;;
toolchain) tar -x -O -f "$d/stdin.toolchain" flake.lock >"$d/held-lock"
    tar -x -O -f "$d/stdin.toolchain" machine/values.json >"$d/server-values"
    set -f; set -- $last; shift $(($# - 2)); printf '%s\n%s\n' "$1" "$2" >"$d/marker" ;;
esac
exit 0
"#;

// `ssh-add` writes down its arguments and the agent it was pointed at.
const SSH_ADD: &str = r#"#!/bin/sh
d=${0%/*}
echo "ssh-add" >>"$d/calls"
echo "$* socket=$SSH_AUTH_SOCK" >>"$d/ssh-add-calls"
cat >/dev/null
exit 0
"#;

/// What the store's row holds of `tally`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    None,
    NoKey,
    Key,
}

/// What the server holds of the user of `tally`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum User {
    None,
    Active,
    Retired,
    Purged,
}

/// What a run leaves of `tally`: its entry, the items titled `KEY_TITLE` the vault holds, and
/// the server's user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Leaves {
    pub entry: Entry,
    pub items: usize,
    pub user: User,
}

/// What an `op` call is made to do wrong.
#[derive(Debug, Clone, Copy)]
pub enum Fault {
    /// The listing the run reads the login key item through.
    Lookup,
    /// The creation of the login key item, whose item is made all the same.
    KeyItemAnswerLost,
    /// The first write of the row.
    EntryWrite,
    /// The second write of the row, the entry with its key.
    KeyWrite,
    /// The deletion of the login key item.
    KeyItemDelete,
    /// The third write of the row, the state an apply made.
    StateWrite,
}

/// What one run did.
pub struct Went {
    pub plan: Plan,
    pub events: Vec<Event>,
    pub ended: Result<Ending, Error>,
    /// The calls of the run alone.
    pub calls: Vec<String>,
    pub op_calls: usize,
}

impl Went {
    pub fn ending(&self) -> Ending {
        *self.ended.as_ref().expect("the run ended")
    }
}

pub struct Apps {
    pub world: World,
    op: Option<OpClient>,
    dir: PathBuf,
    fault: Cell<Option<Fault>>,
    // What the wait's looks find, in turn and then `Answers`; the hosts they were taken at; and
    // how long the wait lasts, which is no time unless a test sets it.
    says: Rc<RefCell<VecDeque<Service>>>,
    hosts: Rc<RefCell<Vec<String>>>,
    window: Cell<Duration>,
    check: Box<dyn Fn(&str) -> Service>,
    // The wait looks with curl, the stand-in `curl` answering, and not with `check`.
    by_curl: Cell<bool>,
}

pub fn app(name: &str) -> AppName {
    AppName::try_from(name.to_owned()).unwrap()
}

/// `AddApp` of `app` to `orchard`.
pub fn add(name: &str, port: Option<u32>, private: Option<&str>, public: Option<&str>) -> Action {
    Action::AddApp {
        server: orchard_name(),
        app: app(name),
        port: port.map(|port| Port::try_from(port).unwrap()),
        private: private.map(|name| ServiceName::try_from(name.to_owned()).unwrap()),
        public: public.map(|host| Hostname::try_from(host.to_owned()).unwrap()),
    }
}

pub fn tally() -> Action {
    add("tally", Some(18080), Some("tally"), None)
}

/// `RemoveApp` of `tally` from `orchard`.
pub fn remove_tally(purge: bool) -> Action {
    Action::RemoveApp {
        server: orchard_name(),
        app: app("tally"),
        purge,
    }
}

/// `RemoveApp` of the app `name` from `orchard`.
pub fn remove_app(name: &str, purge: bool) -> Action {
    Action::RemoveApp {
        server: orchard_name(),
        app: app(name),
        purge,
    }
}

/// The names of the apps a request holds, as the server was sent it.
pub fn keys_of(sent: &str) -> Vec<String> {
    let request: serde_json::Value = serde_json::from_str(sent).unwrap();
    request["apps"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect()
}

pub fn lantern() -> Action {
    add("lantern", Some(18090), None, Some("lantern.example.test"))
}

pub const SERVICE_TALLY: &str = "tailscale_service.private[\"tally\"]";
pub const TUNNEL: &str = "cloudflare_zero_trust_tunnel_cloudflared.public[\"orchard\"]";
pub const ROUTE: &str = "cloudflare_zero_trust_tunnel_cloudflared_config.public[\"orchard\"]";
pub const LANTERN: &str = "lantern.example.test";
pub const RECORD_LANTERN: &str = "cloudflare_dns_record.public[\"lantern.example.test\"]";

/// An app of a record: private at its own name, or else public at `host`.
pub fn held_app(port: u32, private: Option<&str>, key: bool) -> App {
    App {
        port: Port::try_from(port).unwrap(),
        private: private.map(|name| ServiceName::try_from(name.to_owned()).unwrap()),
        public: None,
        services: Default::default(),
        secrets: Default::default(),
        environment: None,
        login_key: key.then(|| server().apps[&app("lantern")].login_key.clone().unwrap()),
    }
}

/// The app public at `host`, with its login key when `key`.
pub fn public_app(host: &str, key: bool) -> App {
    App {
        public: Some(Hostname::try_from(host.to_owned()).unwrap()),
        ..held_app(18090, None, key)
    }
}

/// The steps and the ending as one line, "prepare, start 0, done 0, ..., Done"; the output and
/// the notes are left out.
pub fn story(events: &[Event]) -> String {
    let words: Vec<String> = events
        .iter()
        .filter_map(|event| match event {
            Event::Preparing => Some("prepare".to_owned()),
            Event::StepStarted { step } => Some(format!("start {step}")),
            Event::StepDone { step } => Some(format!("done {step}")),
            Event::StepFailed { step, .. } => Some(format!("failed {step}")),
            Event::StepByHand { step } => Some(format!("by hand {step}")),
            Event::Note { .. } | Event::Output { .. } => None,
            Event::Finished { ending } => Some(format!("{ending:?}")),
        })
        .collect();
    words.join(", ")
}

pub fn notes(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Note { message } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

/// A row of a plan.
pub fn row(account: Account, verb: Verb, target: &str, undo: Option<&str>) -> Step {
    Step {
        account,
        verb,
        target: target.to_owned(),
        undo: undo.map(str::to_owned),
        server: None,
        footnote: None,
    }
}

/// The last row of a plan of `tally` on `orchard`.
pub fn record_row() -> Step {
    row(Account::OnePassword, Verb::Record, "app: tally", None)
}

/// The rows a purge of `tally` adds to the server's own: its home and its id, then its key item.
pub fn purge_rows() -> [Step; 2] {
    [
        row(Account::Server, Verb::Remove, "user and home: tally", None),
        row(Account::OnePassword, Verb::Remove, "ssh key: tally", None),
    ]
}

/// Whether `calls` only read: nothing was stored, made, deleted, staged, built or applied. The
/// state of the server is read from 1Password's attachment, which the stand-in counts as other.
pub fn only_reads(calls: &[String]) -> bool {
    let reads = [
        "op list",
        "op get",
        "op other",
        "tofu output",
        "ssh-add",
        "ssh probe",
        "ssh plan",
    ];
    calls.iter().all(|call| reads.contains(&&**call))
}

/// A stop that is heard from the `ask`th time it is asked, counting from 0.
pub fn stop_from(ask: usize) -> impl Fn() -> bool {
    let asked = Cell::new(0);
    move || {
        let this = asked.get();
        asked.set(this + 1);
        this >= ask
    }
}

// The first write of `orchard`: its record and a state that names its machine `instance`.
fn write_orchard(world: &World, record: ServerFile, instance: Option<&str>) {
    let mut text = state_text(1, "line", "opaque");
    if let Some(instance) = instance {
        let outputs = format!(r#""outputs":{{"instance_id":{{"value":"{instance}"}}}},"#);
        text = text.replace(
            r#""encrypted_data""#,
            &format!(r#"{outputs}"encrypted_data""#),
        );
    }
    let state = StateFile::parse(text.into_bytes()).unwrap();
    let row = Write {
        server: orchard_name(),
        record,
        state: Some(state),
    };
    world.store().write(row).unwrap();
}

impl Apps {
    /// `orchard` with no apps, on a server that holds this program's build.
    pub fn new() -> Apps {
        Apps::holding(|_| ())
    }

    /// The same, the record changed by `change`.
    pub fn holding(change: impl FnOnce(&mut ServerFile)) -> Apps {
        Apps::on_machine(change, None)
    }

    /// The same, the server's state naming its machine `instance` as its `instance_id`.
    pub fn on_machine(change: impl FnOnce(&mut ServerFile), instance: Option<&str>) -> Apps {
        let world = World::over_vault();
        let mut record = ServerFile {
            secret_service_account: None,
            apps: BTreeMap::new(),
            ..server()
        };
        change(&mut record);
        world.store().load(&Want::default()).unwrap();
        write_orchard(&world, record, instance);
        let dir = world.work.parent().unwrap().to_owned();
        fs::copy(dir.join("op"), dir.join("op-vault")).unwrap();
        world.set("op", OP);
        world.set("ssh", SSH);
        world.set("ssh-add", SSH_ADD);
        world.set("staged", &format!("{}\n", server_tree::name()));
        world.set("built", "");
        let op = Some(world.op_client());
        let says = Rc::new(RefCell::new(VecDeque::new()));
        let hosts = Rc::new(RefCell::new(Vec::new()));
        let check = {
            let (says, hosts) = (Rc::clone(&says), Rc::clone(&hosts));
            Box::new(move |host: &str| {
                hosts.borrow_mut().push(host.to_owned());
                says.borrow_mut().pop_front().unwrap_or(Service::Answers)
            })
        };
        Apps {
            world,
            op,
            dir,
            fault: Cell::new(None),
            says,
            hosts,
            window: Cell::new(Duration::ZERO),
            check,
            by_curl: Cell::new(false),
        }
    }

    /// The store also holds the volume `pgdata`, attached to the machine `instance`, or free.
    pub fn with_a_volume(self, instance: Option<&str>) -> Apps {
        let record: VolumeFile = serde_json::from_value(serde_json::json!({
            "region": "sgp", "size_gb": 40, "kind": "performance",
            "mount_id": "sgp-0123456789abcd", "instance": instance,
        }))
        .unwrap();
        let text = r#"{"serial":1,"lineage":"vol","resources":[{"mode":"managed","type":"vultr_block_storage","name":"v","instances":[{}]}]}"#;
        let write = VolumeWrite {
            volume: VolumeName::try_from("pgdata".to_owned()).unwrap(),
            record,
            state: Some(StateFile::parse(text.as_bytes().to_vec()).unwrap()),
        };
        self.world.store().write_volume(write).unwrap();
        self
    }

    /// `orchard` with the volume `pgdata` at `/data`, and `bigger` on its machine beside it since a
    /// move that stands at `stage` on the server; `held` are its apps.
    pub fn beside_a_move(stage: &str, held: impl FnOnce(&mut ServerFile)) -> Apps {
        let apps = Apps::on_machine(
            |record| {
                held(record);
                record.volume = Some(SeenVolume {
                    name: VolumeName::try_from("pgdata".to_owned()).unwrap(),
                    instance: "i-1".to_owned().try_into().unwrap(),
                });
            },
            Some("i-1"),
        )
        .with_a_volume(Some("i-1"));
        let pgdata = VolumeName::try_from("pgdata".to_owned()).unwrap();
        let row = apps.world.item_of(&pgdata).unwrap();
        let write = VolumeWrite {
            volume: VolumeName::try_from("bigger".to_owned()).unwrap(),
            record: VolumeFile {
                mount_id: "sgp-bigger".to_owned().try_into().unwrap(),
                ..row.record
            },
            state: row.state,
        };
        apps.world.store().write_volume(write).unwrap();
        let was = "pgdata sgp-0123456789abcd bigger sgp-bigger";
        apps.world.set("move-was", was);
        apps.world.set("move-now", stage);
        apps
    }

    /// `orchard` after an add of `tally` that ended done: its entry with the key, the key item
    /// and its user on the server.
    pub fn added() -> Apps {
        let apps = Apps::new();
        assert_eq!(apps.add(&tally()).ending(), Ending::Done);
        apps
    }

    /// `orchard` that holds the apps `lantern`, with its key, and `sibling`, with none.
    pub fn with_sibling_and_lantern() -> Apps {
        Apps::holding(|record| {
            record
                .apps
                .insert(app("lantern"), held_app(18081, Some("lantern"), true));
            record
                .apps
                .insert(app("sibling"), held_app(19090, Some("sibling"), false));
        })
    }

    /// `orchard` that holds the public apps `hosts` (name, host), with their keys, and the
    /// tunnel's run token in its state; the server's program retires the user of `lantern`.
    pub fn holding_public(hosts: &[(&str, &str)]) -> Apps {
        let apps = Apps::holding(|record| {
            for (name, host) in hosts {
                record.apps.insert(app(name), public_app(host, true));
            }
        });
        apps.world.set("run-token", "the-run-token");
        apps.server_says(
            r#"{"version":1,"steps":[{"step":"user","app":"lantern","did":"removed"}],"notes":[],"failed":null}"#,
        );
        apps
    }

    /// `orchard` with `tally` as drydock 0.7.0 left it: its pair in a note, and the public half in
    /// the record and on the server, which says from now on when a request brings another.
    pub fn with_an_old_note() -> Apps {
        let apps = Apps::holding(|record| {
            record
                .apps
                .insert(app("tally"), held_app(18080, Some("tally"), true));
        });
        apps.world.set("user", "active\n");
        apps.put_old_note();
        let key = apps.entry().unwrap().login_key.unwrap();
        apps.world.set("server-key", key.as_str());
        apps
    }

    /// The note with the login key that the record has for `tally`.
    pub fn put_old_note(&self) {
        let key = self.entry().unwrap().login_key.unwrap();
        self.world
            .put_note(KEY_TITLE, &format!("login key.public key[text]={key}"));
    }

    /// The items titled `KEY_TITLE`: the category and the public half of each, sorted.
    pub fn key_items(&self) -> Vec<(String, String)> {
        let mut items: Vec<_> = fs::read_dir(self.dir.join("vault"))
            .unwrap()
            .map(|item| item.unwrap().path())
            .filter(|path| {
                fs::read_to_string(path.join("title"))
                    .is_ok_and(|title| title.trim_end() == KEY_TITLE)
            })
            .map(|path| {
                let read = |file: &str| fs::read_to_string(path.join(file)).unwrap();
                let public = read("fields")
                    .lines()
                    .find_map(|line| line.split_once("public key\t"))
                    .map(|(_, key)| key.to_owned())
                    .unwrap_or_default();
                (read("category").trim_end().to_owned(), public)
            })
            .collect();
        items.sort();
        items
    }

    /// The login key of `tally` that the server holds.
    pub fn server_key(&self) -> String {
        self.world.recorded("server-key")
    }

    /// `orchard` with no entry of `tally` while 1Password still holds its key item.
    pub fn holding_only_the_key_item() -> Apps {
        let apps = Apps::new();
        apps.world.put_item(KEY_TITLE, "drydock");
        apps
    }

    /// `orchard` made again after a destroy, with no apps yet.
    pub fn make_the_server_again(&self) {
        let record = ServerFile {
            secret_service_account: None,
            apps: BTreeMap::new(),
            ..server()
        };
        write_orchard(&self.world, record, None);
        self.world.set("plan-summary", "");
        self.world.set("server-token", "");
    }

    pub fn without_op(mut self) -> Apps {
        self.op = None;
        self
    }

    pub fn engine(&self) -> Engine<'_> {
        let engine = self.world.engine_without_op();
        let engine = if self.by_curl.get() {
            engine
        } else {
            engine.with_service_check(&*self.check)
        };
        let mut engine = match &self.op {
            Some(op) => engine.with_op(op),
            None => engine,
        };
        engine.service_window = self.window.get();
        engine.service_pause = Duration::ZERO;
        engine
    }

    /// The wait's looks find `says` in turn, then an answer, for as long as `window`.
    pub fn service_says(&self, says: &[Service], window: Duration) {
        self.says.borrow_mut().extend(says);
        self.window.set(window);
    }

    /// The wait looks over the stand-in `curl`, which exits with `exit`, for as long as `window`.
    pub fn service_by_curl(&self, exit: i32, window: Duration) {
        self.by_curl.set(true);
        self.world.set("https-exit", &exit.to_string());
        self.window.set(window);
    }

    /// The arguments of each look the stand-in `curl` was given, a line each.
    pub fn curl_looks(&self) -> String {
        self.world.recorded("https-looks")
    }

    /// The hosts the wait looked at.
    pub fn service_hosts(&self) -> Vec<String> {
        self.hosts.borrow().clone()
    }

    /// The server has never run: its probe finds nothing.
    pub fn server_never_ran(&self) {
        fs::remove_file(self.dir.join("built")).unwrap();
    }

    /// The server holds the build of another tree.
    pub fn server_holds_another_build(&self) {
        self.world.set("staged", &format!("{}\n", "f".repeat(40)));
    }

    /// What the server's program prints from now on, for a plan and an apply.
    pub fn server_says(&self, outcome: &str) {
        self.world.set("outcome", outcome);
    }

    /// OpenTofu finds `objects` (address, action) to change, and no vendor holds them already.
    pub fn finds(&self, objects: &[(&str, &str)]) {
        let line = |(addr, action): &(&str, &str)| {
            let addr = addr.replace('"', "\\\"");
            format!(
                r#"{{"type":"planned_change","change":{{"resource":{{"addr":"{addr}"}},"action":"{action}"}}}}"#
            )
        };
        let mut said: Vec<String> = objects.iter().map(line).collect();
        said.push(format!(
            r#"{{"type":"change_summary","changes":{{"add":{},"change":0,"remove":0}}}}"#,
            objects.len()
        ));
        self.world.put_cloudflare_item();
        self.world.set("plan-summary", &said.join("\n"));
        self.world.set("apply-settles", "");
        self.world.set("logs-tofu", "");
        self.world.set("curl-out.services", r#"{"vipServices":[]}"#);
        let none = r#"{"success":true,"result":[]}"#;
        let zone = r#"{"success":true,"result":[{"id":"zone1"}]}"#;
        self.world.set("curl-out.zone-example.test", zone);
        for host in ["lantern", "loom"] {
            self.world
                .set(&format!("curl-out.record-{host}.example.test"), none);
        }
    }

    /// What the server's program prints from now on for an apply alone.
    pub fn apply_says(&self, outcome: &str) {
        self.world.set("apply-outcome", outcome);
    }

    /// The `ssh` calls of `kind` (`probe`, `stage`, `build`, `plan`, `apply`, `stop`) exit with
    /// `status` after saying `said`.
    pub fn ssh_call_fails(&self, kind: &str, status: u32, said: &str) {
        self.world.set(&format!("fail-{kind}"), &status.to_string());
        self.world.set(&format!("err-{kind}"), said);
    }

    /// The `ssh` calls of `kind` say `said` on standard error, and still end well.
    pub fn ssh_call_says(&self, kind: &str, said: &str) {
        self.world.set(&format!("says-{kind}"), said);
    }

    /// The server stops answering `ssh` once its apply has run.
    pub fn ssh_goes_offline_after_the_apply(&self) {
        self.world.set("offline-after-apply", "");
    }

    /// The server's program is asked to apply and its answer says it fails at `step`.
    pub fn apply_fails_at(&self, step: &str) {
        self.world.set("server-fails", step);
    }

    pub fn apply_stops_failing(&self) {
        let _ = fs::remove_file(self.dir.join("server-fails"));
    }

    /// The next run of `go` is made to fail as `fault` says, after its plan.
    pub fn fails(&self, fault: Fault) {
        self.fault.set(Some(fault));
    }

    fn arm(&self, fault: &Fault) {
        let (kind, skip) = match fault {
            Fault::Lookup => ("list", 1),
            Fault::KeyItemAnswerLost => ("create", 0),
            Fault::EntryWrite => ("edit", 0),
            Fault::KeyWrite => ("edit", 1),
            Fault::KeyItemDelete => ("delete", 0),
            Fault::StateWrite => ("edit", 2),
        };
        self.world
            .set(&format!("fail-op-{kind}"), &format!("{skip}\nboom\n"));
    }

    fn disarm(&self) {
        for kind in ["list", "get", "create", "edit", "delete"] {
            let _ = fs::remove_file(self.dir.join(format!("fail-op-{kind}")));
        }
    }

    /// Every call of a stand-in so far, as a line: `op list`, `ssh probe`, `ssh-add`, ...
    pub fn calls(&self) -> Vec<String> {
        self.world
            .recorded("calls")
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The calls made since `mark`, a length of `calls`.
    pub fn calls_after(&self, mark: usize) -> Vec<String> {
        self.calls().split_off(mark)
    }

    /// The plan of `action`, and the calls made to plan it.
    pub fn plan(&self, action: &Action) -> (Result<Plan, Error>, Vec<String>) {
        let mark = self.calls().len();
        let plan = self.engine().plan(action);
        (plan, self.calls_after(mark))
    }

    /// `action` planned, then run with the stop answered by `stop`, the fault of `fails` in
    /// its way when it was set.
    pub fn go(&self, action: &Action, stop: &dyn Fn() -> bool) -> Went {
        let engine = self.engine();
        let plan = engine.plan(action).unwrap();
        let fault = self.fault.take();
        fault.iter().for_each(|fault| self.arm(fault));
        let mark = self.calls().len();
        let counted = self.world.op_calls();
        let mut events = Vec::new();
        let _ = fs::remove_file(self.dir.join("changed"));
        let ended = engine.run(action, &plan, &mut |event| events.push(event), stop);
        self.disarm();
        switching::changed_no_more_than(&plan, &self.world.recorded("changed"));
        Went {
            plan,
            events,
            ended,
            calls: self.calls_after(mark),
            op_calls: self.world.op_calls() - counted,
        }
    }

    /// `action` planned, then run to its end with `knob` set, which is unset after it.
    pub fn go_with_knob(&self, action: &Action, knob: &str, value: &str) -> Went {
        let engine = self.engine();
        let plan = engine.plan(action).unwrap();
        self.world.set(knob, value);
        let mark = self.calls().len();
        let counted = self.world.op_calls();
        let mut events = Vec::new();
        let ended = engine.run(action, &plan, &mut |event| events.push(event), &|| false);
        let _ = fs::remove_file(self.dir.join(knob));
        Went {
            plan,
            events,
            ended,
            calls: self.calls_after(mark),
            op_calls: self.world.op_calls() - counted,
        }
    }

    /// How many pairs 1Password was asked to make so far.
    pub fn creates_of_ssh_keys(&self) -> usize {
        self.every_argument().matches("--ssh-generate-key").count()
    }

    /// `action` run to its end.
    pub fn add(&self, action: &Action) -> Went {
        self.go(action, &|| false)
    }

    /// The row's record.
    pub fn record(&self) -> ServerFile {
        self.world.row().unwrap().record
    }

    pub fn entry(&self) -> Option<App> {
        self.record().apps.remove(&app("tally"))
    }

    /// All the row holds but the apps: the record without them, and the state's serial and
    /// lineage.
    pub fn outside_apps(&self) -> (ServerFile, u64, String) {
        let row = self.world.row().unwrap();
        let state = row.state.unwrap();
        let record = ServerFile {
            apps: BTreeMap::new(),
            ..row.record
        };
        (record, state.serial(), state.lineage().to_owned())
    }

    pub fn leaves(&self) -> Leaves {
        let entry = match self.entry() {
            None => Entry::None,
            Some(app) if app.login_key.is_none() => Entry::NoKey,
            Some(_) => Entry::Key,
        };
        let items = self
            .world
            .vault_titles()
            .iter()
            .filter(|title| *title == KEY_TITLE)
            .count();
        let user = match self.world.recorded("user").trim() {
            "" | "none" => User::None,
            "active" => User::Active,
            "retired" => User::Retired,
            "purged" => User::Purged,
            other => panic!("the stand-in server holds the user {other}"),
        };
        Leaves { entry, items, user }
    }

    /// How many times a run called `op item create` so far, whatever the title.
    pub fn creates(&self) -> usize {
        self.calls()
            .iter()
            .filter(|call| *call == "op create")
            .count()
    }

    /// A file of the item the vault stand-in holds as `KEY_TITLE`: `tags`, `category`, `fields`.
    pub fn key_item(&self, file: &str) -> String {
        fs::read_to_string(self.key_folder().join(file)).unwrap()
    }

    pub fn key_item_has(&self, file: &str) -> bool {
        self.key_folder().join(file).exists()
    }

    fn key_folder(&self) -> PathBuf {
        for item in fs::read_dir(self.dir.join("vault")).unwrap() {
            let path = item.unwrap().path();
            let titled = fs::read_to_string(path.join("title"))
                .is_ok_and(|title| title.trim_end() == KEY_TITLE);
            if titled {
                return path;
            }
        }
        panic!("the vault holds no item titled {KEY_TITLE}");
    }

    /// The agent each `ssh` call used, one line each.
    pub fn ssh_agents(&self) -> Vec<String> {
        self.world
            .recorded("ssh-agents")
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// Each `ssh-add` call, its arguments and the agent it was pointed at.
    pub fn ssh_add_calls(&self) -> Vec<String> {
        self.world
            .recorded("ssh-add-calls")
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// What the stand-in `ssh` was last given on its standard input for a call of `kind`.
    pub fn sent(&self, kind: &str) -> String {
        self.world.recorded(&format!("stdin.{kind}"))
    }

    /// The arguments of every call of `op`, `ssh` and `ssh-add`.
    pub fn every_argument(&self) -> String {
        let mut said = self.world.recorded("ssh-args");
        said.push_str(&self.world.recorded("env-args"));
        said.push_str(&self.world.recorded("ssh-add-calls"));
        for n in 1..=self.world.op_calls() {
            said.push_str(&self.world.recorded(&format!("argv.{n}")));
        }
        said
    }
}
