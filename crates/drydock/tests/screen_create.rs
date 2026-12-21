//! The first-start worker: what it sends the screen while the checks run and once the settings
//! and the operator item are made, over stand-ins of `curl` and of the `op` that keeps a vault.

mod common;
mod screen_rig;
mod support;
#[path = "common/vault.rs"]
mod vault;

use std::fs;
use std::path::{Path, PathBuf};

use common::{FakeOp, NO_WAIT, first, runner_of};
use drydock::operator::{DEFAULT_REGION, DEFAULT_SIZE, FirstStart};
use drydock::screen::{Cloudflare, Msg, create_action, create_worker};
use drydock::store::{OnePasswordStore, Store};
use drydock::vendor::Check;
use drydock_core::process::{Cancel, Runner, Secret};
use drydock_core::types::Zone;
use screen_rig::CountingStore;
use support::Scratch;
use vault::VAULT_OP;

const NETWORKS: &str = r#"{"vpcs":[{"id":"b2","description":"orchard-net"}]}"#;
const SYSTEMS: &str = r#"{"os":[{"id":2,"name":"Ubuntu 26.04 LTS x64"}]}"#;
const TOKEN: &str = r#"{"access_token":"tskey-api-tok123"}"#;
const DEVICES: &str = r#"{"devices":[{"name":"mac.example-tailnet.ts.net"}]}"#;
const ZONES: &str = r#"{"success":true,"result":[{"name":"example.test","account":{"id":"acc1"}}],"result_info":{"total_pages":1}}"#;

// While a file `refuse-operator` lies beside it, the stand-in `op` refuses to make an item
// titled `operator`, as a 1Password that is down at the last write does.
const REFUSE_OPERATOR: &str = "v=$d/vault\n[ -f \"$d/refuse-operator\" ] && grep -q '\"title\":\"operator\"' \"$d/stdin.$n\" && { echo '[ERROR] 1Password could not make the item' >&2; exit 1; }\n";

struct Rig {
    op: FakeOp,
    curl: PathBuf,
    tofu: PathBuf,
}

fn rig(vpcs: &str) -> Rig {
    let op = FakeOp::new(&[]);
    op.script("op", &VAULT_OP.replacen("v=$d/vault\n", REFUSE_OPERATOR, 1));
    let curl = op.curl(&[
        ("vpcs", vpcs, 0),
        ("os", SYSTEMS, 0),
        ("token", TOKEN, 0),
        ("devices", DEVICES, 0),
        ("zones-1", ZONES, 0),
    ]);
    let tofu = op.tofu();
    Rig { op, curl, tofu }
}

impl Rig {
    fn runner(&self) -> Runner {
        runner_of(&[("DRYDOCK_CURL", &self.curl), ("DRYDOCK_TOFU", &self.tofu)])
    }

    fn store(&self) -> OnePasswordStore {
        OnePasswordStore::new(self.op.child())
    }

    // What one first start sends the screen.
    fn start(&self, store: &dyn Store) -> Vec<Msg> {
        self.start_on(&self.runner(), &self.op.child(), store)
    }

    fn start_on(&self, runner: &Runner, op: &drydock::op::OpClient, store: &dyn Store) -> Vec<Msg> {
        let mut sent = Vec::new();
        create_action(runner, op, store, &first(), &mut |msg| sent.push(msg));
        sent
    }

    fn titles(&self) -> Vec<String> {
        let mut titles = self.op.child().items("drydock").unwrap();
        titles.sort();
        titles
    }

    fn refuse_the_operator_item(&self, refuse: bool) {
        let flag = self.op.path().with_file_name("refuse-operator");
        if refuse {
            fs::write(flag, "").unwrap();
        } else {
            fs::remove_file(flag).unwrap();
        }
    }
}

fn outcomes(lines: &[Check]) -> Vec<(&'static str, bool)> {
    lines
        .iter()
        .map(|line| (line.what, line.outcome.is_ok()))
        .collect()
}

#[test]
fn a_failed_check_is_the_only_message_and_nothing_is_written() {
    let rig = rig(r#"{"vpcs":[]}"#);
    let inner = rig.store();
    let store = CountingStore::over(&inner);

    let sent = rig.start(&store);

    let [Msg::Checked(lines)] = &sent[..] else {
        panic!("expected the checks alone, got {} messages", sent.len());
    };
    assert_eq!(
        outcomes(lines),
        [
            ("Vultr network", false),
            ("Vultr OS", true),
            ("Tailscale", true)
        ]
    );
    assert!(store.calls().is_empty(), "{:?}", store.calls());
    assert_eq!(rig.op.recorded("count"), None);
}

#[test]
fn a_first_start_without_opentofu_says_how_to_get_it_and_calls_no_vendor_and_writes_nothing() {
    let rig = rig(NETWORKS);
    let inner = rig.store();
    let store = CountingStore::over(&inner);
    let runner = runner_of(&[
        ("DRYDOCK_CURL", &rig.curl),
        ("DRYDOCK_TOFU", Path::new("/nowhere/tofu")),
    ]);

    let sent = rig.start_on(&runner, &rig.op.child(), &store);

    let [Msg::Created(Err(refused))] = &sent[..] else {
        panic!("expected the refusal alone, got {} messages", sent.len());
    };
    assert_eq!(
        refused.message,
        "OpenTofu is not installed: drydock needs the program \"tofu\" on its PATH (https://opentofu.org/docs/intro/install/); or set DRYDOCK_TOFU to where it is"
    );
    assert_eq!(rig.op.curl_run(1), None);
    assert!(store.calls().is_empty(), "{:?}", store.calls());
    assert_eq!(rig.op.recorded("count"), None);
}

#[test]
fn a_first_start_sends_its_checks_and_then_the_home_read_from_the_settings_it_made() {
    let rig = rig(NETWORKS);

    let inner = rig.store();
    let store = CountingStore::over(&inner);

    let sent = rig.start(&store);

    let [Msg::Checked(lines), Msg::Created(Ok(home))] = &sent[..] else {
        panic!(
            "expected the checks and the home, got {} messages",
            sent.len()
        );
    };
    assert_eq!(
        outcomes(lines),
        [
            ("Vultr network", true),
            ("Vultr OS", true),
            ("Tailscale", true)
        ]
    );
    assert_eq!(home.vault, "drydock");
    assert!(home.servers.is_empty());
    assert_eq!(home.note, None);
    let defaults = home.defaults.as_ref().unwrap();
    assert_eq!(
        (defaults.region.as_str(), defaults.size.as_str()),
        (DEFAULT_REGION, DEFAULT_SIZE)
    );
    assert_eq!(rig.titles(), ["admin key", "operator", "settings"]);
    // The first start's own look, its settings, and the one load that makes the home.
    assert_eq!(store.calls(), ["load", "save_settings", "load"]);
}

#[test]
fn the_home_after_a_first_start_names_the_vault_of_the_client() {
    let rig = rig(NETWORKS);
    fs::write(rig.op.path().with_file_name("vault-name"), "ops").unwrap();
    let op = rig.op.client(NO_WAIT, &[("DRYDOCK_VAULT", "ops")]);
    let store = OnePasswordStore::new(rig.op.client(NO_WAIT, &[("DRYDOCK_VAULT", "ops")]));

    let sent = rig.start_on(&rig.runner(), &op, &store);

    let [Msg::Checked(_), Msg::Created(Ok(home))] = &sent[..] else {
        panic!(
            "expected the checks and the home, got {} messages",
            sent.len()
        );
    };
    assert_eq!(home.vault, "ops");
}

#[test]
fn the_home_after_a_first_start_with_a_cloudflare_token_lists_the_domains_it_kept() {
    let rig = rig(NETWORKS);
    let token = Secret::token("cf_TOKEN-0123.abc".to_owned()).unwrap();
    let first = FirstStart {
        cloudflare: Some(token),
        ..first()
    };
    let mut sent = Vec::new();

    create_action(
        &rig.runner(),
        &rig.op.child(),
        &rig.store(),
        &first,
        &mut |msg| sent.push(msg),
    );

    let [Msg::Checked(_), Msg::Created(Ok(home))] = &sent[..] else {
        panic!(
            "expected the checks and the home, got {} messages",
            sent.len()
        );
    };
    let example = Zone::try_from("example.test".to_owned()).unwrap();
    assert_eq!(home.cloudflare, Cloudflare::Domains(vec![example]));
}

#[test]
fn a_first_start_offers_the_agent_file_for_the_vault_in_use_after_the_home_is_made() {
    let rig = rig(NETWORKS);
    fs::write(rig.op.path().with_file_name("vault-name"), "ops").unwrap();
    let op = rig.op.client(NO_WAIT, &[("DRYDOCK_VAULT", "ops")]);
    let store = OnePasswordStore::new(rig.op.client(NO_WAIT, &[("DRYDOCK_VAULT", "ops")]));
    let home = Scratch::new();
    let mut sent = Vec::new();

    create_worker(
        &rig.runner(),
        &op,
        &store,
        &first(),
        Some(&home.0),
        &mut |msg| sent.push(msg),
    );

    let [
        Msg::Checked(_),
        Msg::Created(Ok(_)),
        Msg::AgentFile(Ok(Some(change))),
    ] = &sent[..]
    else {
        panic!(
            "expected the checks, the home and the offer, got {} messages",
            sent.len()
        );
    };
    assert_eq!(change.vault, "ops");
}

#[test]
fn a_first_start_that_made_no_home_offers_no_agent_file() {
    let rig = rig(r#"{"vpcs":[]}"#);
    let home = Scratch::new();
    let mut sent = Vec::new();

    create_worker(
        &rig.runner(),
        &rig.op.child(),
        &rig.store(),
        &first(),
        Some(&home.0),
        &mut |msg| sent.push(msg),
    );

    assert!(
        matches!(&sent[..], [Msg::Checked(_)]),
        "{} messages",
        sent.len()
    );
}

#[test]
fn a_vault_that_is_set_up_already_is_refused_with_the_first_starts_own_words() {
    let rig = rig(NETWORKS);
    rig.start(&rig.store());

    let inner = rig.store();
    let store = CountingStore::over(&inner);

    let sent = rig.start(&store);

    let [Msg::Checked(_), Msg::Created(Err(refused))] = &sent[..] else {
        panic!(
            "expected the checks and a refusal, got {} messages",
            sent.len()
        );
    };
    assert!(
        refused.message.contains("already in vault drydock"),
        "{}",
        refused.message
    );
    // The refusal comes from the operator item, before the store is asked anything.
    assert!(store.calls().is_empty(), "{:?}", store.calls());
}

#[test]
fn a_home_that_cannot_be_read_after_the_first_start_is_its_error_after_every_check() {
    let rig = rig(NETWORKS);
    let inner = rig.store();
    // The first start's own look at the store is the first load.
    let store = CountingStore::over(&inner).failing_loads_after(1);

    let sent = rig.start(&store);

    let [Msg::Checked(_), Msg::Created(Err(error))] = &sent[..] else {
        panic!(
            "expected the checks and an error, got {} messages",
            sent.len()
        );
    };
    assert_eq!(error.message, "boom");
    assert_eq!(rig.titles(), ["admin key", "operator", "settings"]);
}

#[test]
fn an_operator_item_that_cannot_be_made_leaves_the_settings_and_a_repeat_completes_the_start() {
    let rig = rig(NETWORKS);
    rig.refuse_the_operator_item(true);

    let sent = rig.start(&rig.store());

    let [Msg::Checked(_), Msg::Created(Err(error))] = &sent[..] else {
        panic!(
            "expected the checks and an error, got {} messages",
            sent.len()
        );
    };
    assert!(
        error.message.contains("1Password could not make the item"),
        "{}",
        error.message
    );
    assert_eq!(rig.titles(), ["admin key", "settings"]);
    rig.refuse_the_operator_item(false);

    let again = rig.start(&rig.store());

    assert!(matches!(&again[..], [Msg::Checked(_), Msg::Created(Ok(_))]));
    assert_eq!(rig.titles(), ["admin key", "operator", "settings"]);
}

#[test]
fn a_first_start_that_is_cancelled_before_it_begins_writes_nothing() {
    let rig = rig(NETWORKS);
    let cancel = Cancel::new();
    cancel.cancel();
    let inner = rig.store();
    let store = CountingStore::over(&inner);

    let sent = rig.start_on(
        &rig.runner().with_cancel(&cancel),
        &rig.op.child().with_cancel(&cancel),
        &store,
    );

    assert!(
        !sent.iter().any(|msg| matches!(msg, Msg::Created(Ok(_)))),
        "a cancelled first start made a home"
    );
    assert!(store.calls().is_empty(), "{:?}", store.calls());
    assert_eq!(rig.op.recorded("count"), None);
}
