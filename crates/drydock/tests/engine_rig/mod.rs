//! What a test of the engine stands on: a work folder of its own, the operator item, a store (in
//! memory, or the 1Password store over a stand-in `op` that keeps a vault) and stand-ins for
//! `tofu`, `ssh`, `ssh-agent`, `ssh-add` and `curl`, all in one folder. A test file declares
//! `mod common; mod support; mod engine_rig;`.
//!
//! Knobs are files the test writes beside the stand-ins (`World::set`):
//! - `plan-summary`: what `tofu plan` prints instead of its own count; `plan-summary-targeted`
//!   instead of that when the plan is given a `-target`;
//! - `apply-fails`: the apply writes its state, says this and fails; `apply-writes-nothing`
//!   leaves the state out;
//! - `run-token`: the tunnel's run token that `tofu output` holds;
//! - `tofu-says`: what the apply prints before its summary;
//! - `apply-makes-token`: the run token the state holds once an apply has run;
//! - `apply-settles`: a successful apply leaves nothing more for the plan to find;
//! - `logs-tofu`: `tofu apply` and `tofu output` are also lines of `calls`, among the `op` and `ssh` ones;
//! - `shows`: the host key `ssh` shows (`AAAAC3first` when none);
//! - `server-says`: what the server's program answers an apply with (a mounted and grown volume when none),
//!   `server-offline`: the server does not answer it; each request is a line of `server-requests`;
//! - `staged` and `built`: the tree name the server holds and, once `built` exists, its build,
//!   which the install's probe answers; `build-fails`: the install's build fails with the
//!   standard error it holds; `setup-says`: what the first setup's status says (`status: done`
//!   when none);
//! - `curl-out.<call>`: what `curl` answers for `token`, `devices`, `regions`, `plans`, `instances`,
//!   `services`, `zones-<page>`, `zone-<domain>` and `record-<host>`;
//! - `zones-asked`: what `curl` writes, one line per ask of the list of zones;
//! - the knobs of a volume's stack, in `volume`, of the server as a machine, in `system`, and of a
//!   move, in `moving`.
#![allow(dead_code)]

pub mod destroy;
mod kill;
pub mod moving;
pub mod outputs;
pub mod system;
#[path = "../common/vault.rs"]
pub mod vault;
pub mod volume;

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::Plan;
use drydock::engine::{Action, Engine};
use drydock::model::ServerFile;
use drydock::op::{Item, OpClient};
use drydock::recipe;
use drydock::store::{MemoryStore, OnePasswordStore, ServerRow, Store, Want};
use drydock::workdir::Workdir;
use drydock_core::error::Error;
use drydock_core::process::Runner;
use drydock_core::types::{ServerName, VendorWord};
use serde_json::json;

use crate::common::{FakeOp, NO_WAIT, runner_of};
use crate::support::settings;
use vault::VAULT_OP;

// A plan finds changes until the state exists, an apply writes the next state (the serial after
// the state's own, the same lineage) at the file `-state=` names, and keeps the old one beside it
// as OpenTofu does. Without `-state=` it uses `terraform.tfstate` in its own folder, as OpenTofu
// does. `apply-rewrites` has it write the state again under the serial it was given, with more in
// it; `destroy-empties` has the apply of a destroy's plan leave a state without the machine;
// `instance-id` has the apply give the state that instance_id output.
// Every call leaves what it was given: `tofu-args`, `tofu-env`, `tofu-cwd`, and the state file
// of each call but `init` in `tofu-state`.
const TOFU: &str = r#"#!/bin/sh
d=${0%/*}
grep -q attached_to variables.tf 2>/dev/null && exec "$d/tofu-volume" "$@"
echo "$*" >>"$d/tofu-args"
env >>"$d/tofu-env"
pwd -P >>"$d/tofu-cwd"
state=terraform.tfstate out= last=
for a in "$@"; do case $a in -state=*) state=${a#-state=} ;; -out=*) out=${a#-out=} ;; esac; last=$a; done
[ "$1" = init ] || echo "$state" >>"$d/tofu-state"
[ -e "$d/logs-tofu" ] && case $1 in apply|output) echo "tofu $1" >>"$d/calls" ;; esac
case $1 in
plan)
    [ -n "$out" ] && echo "$*" >"$out"
    summary=$d/plan-summary
    case "$*" in *-target=*) [ -e "$d/plan-summary-targeted" ] && summary=$d/plan-summary-targeted ;; esac
    if [ -e "$summary" ]; then cat "$summary"
    elif [ -s "$state" ]; then echo '{"type":"change_summary","changes":{"add":0,"change":0,"remove":0}}'
    else
        echo '{"type":"planned_change","change":{"resource":{"addr":"vultr_instance.server"},"action":"create"}}'
        echo '{"type":"change_summary","changes":{"add":2,"change":0,"remove":0}}'
    fi ;;
apply)
    [ -f "$last" ] || { echo "no saved plan: $last" >&2; exit 1; }
    : >"$d/applied"
    if [ ! -e "$d/apply-writes-nothing" ]; then
        n=$(sed -n 's/.*"serial": *\([0-9]*\).*/\1/p' "$state" 2>/dev/null); n=$((${n:-0}+1))
        lineage=$(sed -n 's/.*"lineage": *"\([^"]*\)".*/\1/p' "$state" 2>/dev/null); lineage=${lineage:-line-$$-$n}
        [ -s "$state" ] && cp "$state" "$state.backup"
        [ -e "$d/apply-rewrites" ] && { n=$((n-1)); extra=',"rewritten":true'; }
        res='[{"mode":"managed","type":"vultr_instance","name":"server","instances":[{}]}]'
        [ -e "$d/destroy-empties" ] && grep -q -- -destroy "$last" && res='[]'
        [ -e "$d/instance-id" ] && extra="$extra,\"outputs\":{\"instance_id\":{\"value\":\"$(cat "$d/instance-id")\"}}"
        printf '{"serial":%s,"lineage":"%s","resources":%s%s}' "$n" "$lineage" "$res" "$extra" >"$state"
    fi
    if [ -e "$d/apply-fails" ]; then
        echo "{\"type\":\"diagnostic\",\"diagnostic\":{\"severity\":\"error\",\"summary\":\"$(cat "$d/apply-fails")\"}}"
        exit 1
    fi
    [ -e "$d/apply-makes-token" ] && cp "$d/apply-makes-token" "$d/run-token"
    [ -e "$d/apply-settles" ] && rm -f "$d/plan-summary"
    [ -e "$d/tofu-says" ] && cat "$d/tofu-says"
    echo '{"type":"change_summary","changes":{"add":2,"change":0,"remove":0}}' ;;
output)
    if [ -e "$d/run-token" ]; then
        echo "{\"tunnel_run_token\":{\"sensitive\":true,\"value\":\"$(cat "$d/run-token")\"}}"
    else echo '{}'; fi ;;
esac
exit 0
"#;

// The first login learns the host key it is shown (`accept-new`); a recorded one that differs
// from what `shows` holds fails as `ssh` does. `known-hosts-seen` is the known-hosts file the
// call was given.
const SSH: &str = r#"#!/bin/sh
d=${0%/*}
echo "$*" >>"$d/ssh-calls"
known= host=
for a in "$@"; do case $a in -oUserKnownHostsFile=*) known=${a#-oUserKnownHostsFile=} ;; admin@*) host=${a#admin@} ;; esac; done
cp "$known" "$d/known-hosts-seen"
shows=$(cat "$d/shows" 2>/dev/null || echo AAAAC3first)
if [ -s "$known" ]; then
    grep -q " ssh-ed25519 $shows\$" "$known" || { echo "Host key verification failed." >&2; exit 255; }
else
    echo "$host ssh-ed25519 $shows" >"$known"
fi
# The install: it asks the first setup's status, then the probe answers the staged name once a
# build followed the stage, and the build fails with what `build-fails` holds. The toolchain
# switch keeps its tar in `toolchain-tar`, its marker in `marker`, the tar's lock in `held-lock`
# and its values in `server-values`; admin's lists file is `server-lists`. The marker's read
# prints the lists file, else those values once a switch ended well, then the marker and the
# lock. The switch fails with what `toolchain-fails` holds, and else says what `toolchain-says`
# holds on standard error. admin's `~/.gitconfig` is `server-gitconfig`. Each call is a line of
# `install-calls`.
last=; for a in "$@"; do last=$a; done
case $last in *"drydock-server move"*) exec sh "$d/ssh-move" "$last" ;; esac
case $last in *"drydock-server system"*|*"systemctl reboot"*|*boot_id*) exec sh "$d/ssh-system" "$last" ;; esac
case $last in
*".gitconfig"*"cat >"*)
    echo put-gitconfig >>"$d/install-calls"
    cat >"$d/server-gitconfig"; exit 0 ;;
*".gitconfig"*)
    echo gitconfig >>"$d/install-calls"
    cat "$d/server-gitconfig" 2>/dev/null; exit 0 ;;
*"toolchain.sh"*)
    echo toolchain >>"$d/install-calls"
    cat >"$d/toolchain-tar"
    [ -e "$d/toolchain-fails" ] && { cat "$d/toolchain-fails" >&2; exit 1; }
    [ -e "$d/toolchain-says" ] && cat "$d/toolchain-says" >&2
    tar -x -O -f "$d/toolchain-tar" flake.lock >"$d/held-lock"
    tar -x -O -f "$d/toolchain-tar" machine/values.json >"$d/server-values"
    set -f; set -- $last; shift $(($# - 2)); printf '%s\n%s\n' "$1" "$2" >"$d/marker"; exit 0 ;;
*"toolchain.json.new"*)
    echo put-lists >>"$d/install-calls"
    cat >"$d/server-lists"; exit 0 ;;
*"toolchain.applied"*)
    echo marker >>"$d/install-calls"
    if [ -e "$d/server-lists" ]; then f=$d/server-lists; s=file
    elif [ -e "$d/marker" ] && [ -e "$d/server-values" ]; then f=$d/server-values; s=tree
    else f=/dev/null; s=none; fi
    echo "$s $(wc -c <"$f" | tr -d ' ')"; cat "$f"
    cat "$d/marker" 2>/dev/null && cat "$d/held-lock" 2>/dev/null; exit 0 ;;
*"cloud-init status"*)
    echo setup >>"$d/install-calls"
    cat "$d/setup-says" 2>/dev/null || echo "status: done"
    exit 0 ;;
*"cat /var/lib/drydock/stage/COMMIT"*)
    echo probe >>"$d/install-calls"
    [ -e "$d/built" ] && exec cat "$d/staged"
    exit 1 ;;
*"tar -x"*)
    echo stage >>"$d/install-calls"
    cat >/dev/null
    rm -f "$d/built"; echo "${last##* }" >"$d/staged"; exit 0 ;;
*"build --cores"*)
    echo build >>"$d/install-calls"
    [ -e "$d/build-fails" ] && { cat "$d/build-fails" >&2; exit 1; }
    # The person changes git's name and email while the server builds.
    [ -e "$d/build-changes-git" ] && cp "$d/build-changes-git" "$d/git-home/.gitconfig"
    rm -f "$d/knows-no-moves"; : >"$d/built"; exit 0 ;;
*"drydock-server plan"*) echo '{"version":1,"steps":[],"notes":[],"failed":null}'; exit 0 ;;
*"drydock-server apply"*)
    cat >>"$d/server-requests"; echo >>"$d/server-requests"
    [ -e "$d/server-offline" ] && exit 255
    cat "$d/server-says" 2>/dev/null || echo '{"version":1,"steps":[{"step":"storage-mount","did":"created"},{"step":"storage-grow","did":"changed"}],"notes":[],"failed":null}'
    exit 0 ;;
esac
# The server's stop of the tunnel connector: how many applies had run when it was called, and,
# when asked, a stop that fails or that does not answer.
case "$*" in *stop-tunnel*)
    echo "$(grep -c '^apply ' "$d/tofu-args" 2>/dev/null || true)" >>"$d/stops-after-applies"
    [ -e "$d/stop-fails" ] && { echo "sudo: a password is required" >&2; exit 1; }
    [ -e "$d/stop-hangs" ] && exec sleep 30 ;;
esac
# The release of the volume, a line of `calls`; `release-fails` makes it say /data is busy and
# `release-hangs` makes it not answer, `release-slow` answer only after two seconds.
case "$*" in *storage-release*)
    echo "ssh storage-release" >>"$d/calls"
    [ -e "$d/release-hangs" ] && exec sleep 30
    [ -e "$d/release-slow" ] && sleep 2
    [ -e "$d/release-fails" ] && { echo "storage: /data is in use: postgres" >&2; exit 1; }
    echo "storage: unmounted"; exit 0 ;;
esac
exit 0
"#;

// The real `ssh-agent`, which the login waits for on its socket, behind a script.
const SSH_AGENT: &str = "#!/bin/sh\nexec ssh-agent \"$@\"\n";

const SSH_ADD: &str = "#!/bin/sh\ncat >/dev/null\nexit 0\n";

// A request to a name over https (the wait of an add) is written to `https-looks`, one line of
// its arguments each, and answers with the exit status of `https-exit` (0 when it is not there);
// when `https-vanishes` is there it is gone after that request.
// Otherwise it answers the call its URL names with the body of `curl-out.<call>`, and as
// `curl --fail` does (status 22) when there is none; Vultr's server list is empty when it has
// none. Before the first `tofu apply` (`applied`) Tailscale lists what `devices-before-apply`
// holds, when it is there. Each read of main's toolchain lock is a line of `lock-reads`.
const CURL: &str = r#"#!/bin/sh
d=${0%/*}
for a in "$@"; do url=$a; done
case $url in */v2/blocks*) exec sh "$d/curl-blocks" "$@" ;; esac
cat >/dev/null
case $url in
*/oauth/token) k=token ;;
*/devices) k=devices ;;
*/v2/regions*) k=regions ;;
*/v2/plans*) k=plans ;;
*/v2/vpcs*) k=vpcs ;;
*/v2/instances*) k=instances; [ -e "$d/curl-out.instances" ] || { echo '{"instances":[]}'; exit 0; } ;;
*/services) k=services ;;
*/recipe/server/pins.json) k=pins ;;
*/toolchain/flake.lock) k=lock; echo read >>"$d/lock-reads" ;;
https://*/) echo "$*" >>"$d/https-looks"; [ -e "$d/https-vanishes" ] && rm "$0"; exit "$(cat "$d/https-exit" 2>/dev/null || echo 0)" ;;
*/zones?page=*) echo "$url" >>"$d/zones-asked"; p=${url#*page=}; k=zones-${p%%&*} ;;
*/zones?name=*) k=zone-${url#*name=} ;;
*/dns_records?name=*) k=record-${url#*name=} ;;
esac
[ "$k" = devices ] && [ -e "$d/devices-before-apply" ] && [ ! -e "$d/applied" ] && { cat "$d/devices-before-apply"; exit 0; }
[ -e "$d/curl-out.$k" ] || exit 22
cat "$d/curl-out.$k"
"#;

/// When the packages of the lock main serves were committed: 17 Dec 2026.
pub const MAIN_DATE: u64 = 1_797_465_600;

/// A lock of the inputs this program carries, each at a revision of its own committed at
/// `last_modified`: what main serves.
pub fn main_lock(last_modified: u64) -> String {
    let mut lock: serde_json::Value =
        serde_json::from_slice(drydock::toolchain_tree::lock()).unwrap();
    for node in lock["nodes"].as_object_mut().unwrap().values_mut() {
        if let Some(locked) = node.get_mut("locked") {
            locked["rev"] = format!("{:040x}", last_modified).into();
            locked["narHash"] = "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".into();
            locked["lastModified"] = last_modified.into();
        }
    }
    lock.to_string()
}

const TOKEN: &str =
    r#"{"access_token":"tskey-api-tok123","token_type":"Bearer","expires_in":3600}"#;

// Tailscale lists `orchard` as joined, with the servers' tag of the settings.
const ORCHARD_JOINED: &str = r#"{"devices":[{"nodeId":"n1","name":"orchard.example-tailnet.ts.net","hostname":"orchard","tags":["tag:drydock-server"]}]}"#;

const REGIONS: &str = r#"{"regions":[{"id":"sgp","city":"Singapore","country":"SG"},{"id":"ewr","city":"New Jersey","country":"US"}]}"#;

// The network of the settings' description, one in each region Vultr sells.
const NETWORKS: &str = r#"{"vpcs":[{"id":"v1","description":"private-net","region":"sgp"},{"id":"v2","description":"private-net","region":"ewr"}]}"#;

const PLANS: &str = r#"{"plans":[{"id":"vc2-1c-2gb","locations":["sgp","ewr"]},{"id":"vc2-2c-4gb","locations":["ewr"]}]}"#;

/// What `tofu plan` prints for one change and nothing added or destroyed; for `plan-summary`.
pub const ONE_CHANGE: &str =
    r#"{"type":"change_summary","changes":{"add":0,"change":1,"remove":0}}"#;

/// What `tofu plan` prints for the machine replaced by a new one; for `plan-summary`.
pub const REPLACE_MACHINE: &str = concat!(
    r#"{"type":"planned_change","change":{"resource":{"addr":"vultr_instance.server"},"action":"replace"}}"#,
    "\n",
    r#"{"type":"change_summary","changes":{"add":1,"change":0,"remove":1}}"#,
);

/// The arguments of `op` with which an owner changes the serial the item of `orchard` says its
/// state has, so that its marks and its attachment disagree; for `World::by_hand`.
pub const EDIT_MARKS: [&str; 6] = [
    "item",
    "edit",
    "server orchard",
    "--vault",
    "drydock",
    "machine.state serial[text]=9",
];

pub fn orchard_name() -> ServerName {
    ServerName::try_from("orchard".to_owned()).unwrap()
}

/// `New orchard`, with the region and size a person gave, if any.
pub fn orchard_in(region: Option<&str>, size: Option<&str>) -> Action {
    let word = |w: &str| VendorWord::try_from(w.to_owned()).unwrap();
    Action::New {
        name: orchard_name(),
        region: region.map(word),
        size: size.map(word),
        storage: None,
        profiles: None,
        packages: None,
    }
}

pub fn orchard() -> Action {
    orchard_in(None, None)
}

/// The text of a state file with the given marks; `body` tells two states of one mark apart. It
/// holds the machine, as the state of a server that was made does.
pub fn state_text(serial: u64, lineage: &str, body: &str) -> String {
    format!(
        r#"{{"serial":{serial},"lineage":"{lineage}","resources":[{{"mode":"managed","type":"vultr_instance","name":"server","instances":[{{}}]}}],"encrypted_data":"{body}"}}"#
    )
}

/// A world whose server was made, with the record and the lineage of the state its row holds.
pub fn made(world: World) -> (World, ServerFile, String) {
    world.go(&|| false);
    held(world)
}

/// The same for a server whose first run stopped after its install: it is still being made, so
/// `server new` finishes it.
pub fn half_made(world: World) -> (World, ServerFile, String) {
    world.go_half_way();
    held(world)
}

fn held(world: World) -> (World, ServerFile, String) {
    let row = world.row().unwrap();
    let lineage = row.state.unwrap().lineage().to_owned();
    (world, row.record, lineage)
}

/// The story of a new server's run that does each of its six steps.
pub const NEW_DONE: &str = "start 0, done 0, start 1, done 1, start 2, done 2, start 3, done 3, start 4, done 4, start 5, done 5, Done";

/// The steps and the ending as one line, "start 0, done 0, …, Done"; the preparing, the output
/// and the notes are left out.
pub fn story(events: &[Event]) -> String {
    let words: Vec<String> = events
        .iter()
        .filter_map(|e| match e {
            Event::StepStarted { step } => Some(format!("start {step}")),
            Event::StepDone { step } => Some(format!("done {step}")),
            Event::StepFailed { step, .. } => Some(format!("failed {step}")),
            Event::StepByHand { step } => Some(format!("by hand {step}")),
            Event::Preparing | Event::Note { .. } | Event::Output { .. } => None,
            Event::Finished { ending } => Some(format!("{ending:?}")),
        })
        .collect();
    words.join(", ")
}

/// The message of the first step that failed.
pub fn what_failed(events: &[Event]) -> String {
    events
        .iter()
        .find_map(|e| match e {
            Event::StepFailed { message, .. } => Some(message.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

// The operator item as 1Password gives it in the vault `vault_id`, and the SSH Key item holding
// the admin key, built through a canned `op` that is gone before the world's own stand-ins
// exist: one test holds one set at a time. The item never changes, and the two runs of `op`
// it takes cost about 80 ms, so a test binary builds each once.
pub fn operator_item(vault_id: &str) -> Arc<Item> {
    static ITEMS: Mutex<BTreeMap<String, Arc<Item>>> = Mutex::new(BTreeMap::new());
    let mut items = ITEMS.lock().unwrap_or_else(|e| e.into_inner());
    let item = items
        .entry(vault_id.to_owned())
        .or_insert_with(|| Arc::new(build_operator_item(vault_id)));
    Arc::clone(item)
}

fn build_operator_item(vault_id: &str) -> Item {
    let operator = json!({"id": "x", "title": "operator", "vault": {"id": vault_id, "name": "drydock"}, "fields": [
        {"label": "vultr api key", "value": "vultr-value"},
        {"label": "tailscale client id", "value": "client-id-value"},
        {"label": "tailscale client secret", "value": "client-secret-value"},
    ]})
    .to_string();
    let admin = json!({"id": "s", "title": "admin key", "fields": [
        {"id": "private_key", "type": "SSHKEY", "label": "private key", "value": "PKCS8",
         "ssh_formats": {"openssh": {"value": "private-login-key"}}},
        {"id": "public_key", "type": "STRING", "label": "public key", "value": "ssh-ed25519 AAAAC3public"},
    ]})
    .to_string();
    let op = FakeOp::new(&[(&operator, "", 0), (&admin, "", 0)]);
    op.client(NO_WAIT, &[])
        .operator_item(|_| {})
        .unwrap()
        .unwrap()
}

pub struct World {
    fake: FakeOp,
    dir: PathBuf,
    /// The folder the engine works in.
    pub work: PathBuf,
    pub workdir: Workdir,
    store: Box<dyn Store>,
    item: Arc<Item>,
    // The operator item as a run under another vault of the same name, in another account, reads
    // it; built here because a canned `op` cannot be made once the world's stand-ins exist.
    elsewhere: Arc<Item>,
    // The operator item as an answer that gives the vault no id.
    unnamed: Arc<Item>,
    runner: Runner,
    op: OpClient,
}

/// What one `New orchard` did.
pub struct Ran {
    pub plan: Plan,
    pub events: Vec<Event>,
    pub ending: Ending,
}

impl World {
    /// The store is in memory.
    pub fn in_memory() -> World {
        World::new(false)
    }

    /// The store is the 1Password store over the stand-in `op` that keeps a vault.
    pub fn over_vault() -> World {
        World::new(true)
    }

    fn new(vault: bool) -> World {
        let item = operator_item("vault-a");
        let elsewhere = operator_item("vault-b");
        let unnamed = operator_item("");
        let fake = FakeOp::new(&[]);
        let dir = fake.path().parent().unwrap().to_owned();
        // A destroy lists the vault for the keys of the server whichever store holds its row.
        fake.script("op", VAULT_OP);
        let store: Box<dyn Store> = if vault {
            Box::new(OnePasswordStore::new(fake.child()))
        } else {
            Box::new(MemoryStore::new())
        };
        store.load(&Want::default()).unwrap();
        store.save_settings(&settings()).unwrap();
        let script = |name: &str, body: &str| fake.script(name, body);
        let runner = runner_of(&[
            ("DRYDOCK_TOFU", &script("tofu", TOFU)),
            ("DRYDOCK_SSH", &script("ssh", SSH)),
            ("DRYDOCK_SSH_AGENT", &script("ssh-agent", SSH_AGENT)),
            ("DRYDOCK_SSH_ADD", &script("ssh-add", SSH_ADD)),
            ("DRYDOCK_CURL", &script("curl", CURL)),
            ("DRYDOCK_GIT", &fake.git()),
        ]);
        script("tofu-volume", volume::TOFU_VOLUME);
        script("ssh-system", system::SYSTEM);
        script("ssh-move", moving::SERVER);
        script("curl-blocks", moving::VULTR);
        let work = dir.join("work");
        let world = World {
            workdir: Workdir::new(&work),
            op: fake.child(),
            fake,
            dir,
            work,
            store,
            item,
            elsewhere,
            unnamed,
            runner,
        };
        world.set("curl-out.token", TOKEN);
        world.set("curl-out.devices", ORCHARD_JOINED);
        // Every new server's size is looked up before its plan.
        world.set("curl-out.plans", PLANS);
        // Every plan of a server looks its network up.
        world.set("curl-out.vpcs", NETWORKS);
        world.set("devices-before-apply", r#"{"devices":[]}"#);
        world.set("curl-out.lock", &main_lock(MAIN_DATE));
        world.set("curl-out.pins", &system::pins(system::PINNED, "2026-01-02"));
        world
    }

    /// The same world for a run under another vault of the same name: the operator item it reads
    /// has another vault id.
    pub fn under_another_vault(mut self) -> World {
        std::mem::swap(&mut self.item, &mut self.elsewhere);
        self
    }

    /// The same world for a run whose operator item names no vault id.
    pub fn under_a_vault_without_an_id(mut self) -> World {
        std::mem::swap(&mut self.item, &mut self.unnamed);
        self
    }

    /// An engine whose joins wait no time, over the stand-in `op` for what it reads besides the
    /// store.
    pub fn engine(&self) -> Engine<'_> {
        self.engine_without_op().with_op(&self.op)
    }

    /// The same engine given no 1Password client.
    pub fn engine_without_op(&self) -> Engine<'_> {
        let mut engine = Engine::new(&self.runner, &*self.store, &self.workdir, &self.item);
        engine.join_window = Duration::ZERO;
        engine.join_pause = Duration::ZERO;
        engine.volume_pause = Duration::ZERO;
        engine.update_pause = Duration::ZERO;
        engine.update_window = Duration::from_secs(60);
        engine
    }

    pub fn set(&self, knob: &str, text: &str) {
        fs::write(self.dir.join(knob), text).unwrap();
    }

    /// The global settings of the stand-in `git`, as `~/.gitconfig` holds them.
    pub fn git_has(&self, settings: &str) {
        fs::write(self.fake.git_home().join(".gitconfig"), settings).unwrap();
    }

    /// Vultr sells the regions sgp and ewr, and the sizes vc2-1c-2gb (both) and vc2-2c-4gb (ewr).
    pub fn vultr_lists(&self) {
        self.set("curl-out.regions", REGIONS);
        self.set("curl-out.plans", PLANS);
    }

    /// `New orchard` from its plan to its end; a person asks to stop when `stop` says so.
    pub fn go(&self, stop: &dyn Fn() -> bool) -> Ran {
        self.ran(&orchard(), None, stop)
    }

    /// `action` from its plan to its end; a person asks to stop when `stop` says so.
    pub fn go_with(&self, action: &Action, stop: &dyn Fn() -> bool) -> Ran {
        self.ran(action, None, stop)
    }

    /// `New orchard` whose person asks to stop from the start of step `step` on.
    pub fn go_asking_during(&self, step: usize) -> Ran {
        self.ran(&orchard(), Some(step), &|| false)
    }

    /// `New orchard` that stops after its install: the server is stored and its making has not
    /// ended, so that `server new` finishes it.
    pub fn go_half_way(&self) -> Ran {
        self.go_asking_during(3)
    }

    fn ran(&self, action: &Action, asking: Option<usize>, stop: &dyn Fn() -> bool) -> Ran {
        let asked = Cell::new(false);
        let engine = self.engine();
        let plan = engine.plan(action).unwrap();
        let mut events = Vec::new();
        let mut emit = |event: Event| {
            asked.set(
                asked.get() || matches!(event, Event::StepStarted { step } if Some(step) == asking),
            );
            events.push(event);
        };
        let ending = engine
            .run(action, &plan, &mut emit, &|| asked.get() || stop())
            .unwrap();
        Ran {
            plan,
            events,
            ending,
        }
    }

    /// A run of `New orchard` with a plan that is not what would now be done: its error, and
    /// what it said.
    pub fn run_a_changed_plan(&self) -> (Error, Vec<Event>) {
        let engine = self.engine();
        let mut shown = engine.plan(&orchard()).unwrap();
        shown.steps[0].target.push_str(" and more");
        let mut events = Vec::new();
        let refused = engine
            .run(&orchard(), &shown, &mut |e| events.push(e), &|| false)
            .unwrap_err();
        (refused, events)
    }

    /// The store's row of `orchard`, with its state. Over the vault it costs `op` calls.
    pub fn row(&self) -> Option<ServerRow> {
        let want = Want {
            states: BTreeSet::from([orchard_name()]),
            ..Want::default()
        };
        self.store
            .load(&want)
            .unwrap()
            .servers
            .remove(&orchard_name())
    }

    pub fn host_key(&self) -> Option<String> {
        self.row()?.record.host_key.map(|key| key.to_string())
    }

    /// How many calls the stand-in `op` has had, which only the vault store makes.
    pub fn op_calls(&self) -> usize {
        self.recorded("count").trim().parse().unwrap_or(0)
    }

    pub fn recorded(&self, file: &str) -> String {
        self.fake.recorded(file).unwrap_or_default()
    }

    pub fn applies(&self) -> usize {
        let args = self.recorded("tofu-args");
        args.lines().filter(|l| l.starts_with("apply ")).count()
    }

    /// The state file each `tofu` call but `init` was given.
    pub fn tofu_states(&self) -> BTreeSet<String> {
        self.recorded("tofu-state")
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The folder each `tofu` call ran in, as the system names it.
    pub fn tofu_cwds(&self) -> BTreeSet<String> {
        self.recorded("tofu-cwd")
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The unpacked recipe folder, as the system names it; it exists once something unpacked it.
    pub fn recipe_dir(&self) -> PathBuf {
        fs::canonicalize(self.workdir.recipe_dir(&recipe::hash())).unwrap()
    }

    /// The files in the recipe folder, and the files the recipe is made of.
    pub fn recipe_files(&self) -> (Vec<String>, Vec<String>) {
        let mut made_of: Vec<String> = recipe::files()
            .iter()
            .map(|(name, _)| (*name).to_owned())
            .collect();
        made_of.sort();
        (
            files_under(&self.workdir.recipe_dir(&recipe::hash())),
            made_of,
        )
    }

    /// The files anywhere in the work folder that are named like a state, its backup or a plan.
    pub fn state_like_files(&self) -> Vec<String> {
        let mut names = files_under(&self.work);
        names.retain(|name| {
            ["tfstate", "tfplan", "backup"]
                .iter()
                .any(|word| name.contains(word))
        });
        names
    }

    pub fn server_folder_exists(&self) -> bool {
        self.work.join("servers/orchard").exists()
    }

    /// The store the engine reads and writes.
    pub fn store(&self) -> &dyn Store {
        &*self.store
    }

    /// What an owner does in 1Password: a call of the stand-in `op` that no store made.
    pub fn by_hand(&self, args: &[&str]) {
        let out = Command::new(self.dir.join("op"))
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// The server's folder, where a killed run leaves its state and its record.
    pub fn server_folder(&self) -> PathBuf {
        self.work.join("servers/orchard")
    }
}

// Every file under `dir`, by its path from `dir`, sorted.
fn files_under(dir: &Path) -> Vec<String> {
    let mut names = Vec::new();
    let mut folders = vec![dir.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                names.push(path.strip_prefix(dir).unwrap().display().to_string());
            }
        }
    }
    names.sort();
    names
}
