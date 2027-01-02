//! The first start: nothing is written until the vendors' checks are all ok; then the settings
//! are saved and the operator item is made last, so a start that stopped between the two is
//! completed by the next and only a vault that holds the item is refused. Run against a stand-in
//! `op` that keeps a vault and the 1Password store over it.

mod common;
#[path = "common/vault.rs"]
mod vault;

use common::{FakeOp, first, runner_of};
use drydock::model::Settings;
use drydock::operator::{FirstStart, first_start};
use drydock::store::{OnePasswordStore, Store, Want};
use drydock::vendor::Check;
use drydock_core::error::Result;
use drydock_core::process::{Runner, Secret};
use serde_json::{Value, json};
use vault::VAULT_OP;

const NETWORKS: &str = r#"{"vpcs":[{"id":"b2","description":"orchard-net","region":"ewr"}]}"#;
const SYSTEMS: &str = r#"{"os":[{"id":2,"name":"Ubuntu 26.04 LTS x64"}]}"#;
const TOKEN: &str = r#"{"access_token":"tskey-api-tok123"}"#;
const DEVICES: &str = r#"{"devices":[{"name":"mac.example-tailnet.ts.net"}]}"#;
const ACCEPTED: (&str, &str, &str) = (NETWORKS, SYSTEMS, TOKEN);
const ZONES: &str = r#"{"success":true,"result":[{"name":"example.test","account":{"id":"acc1"}}],"result_info":{"total_pages":1}}"#;

const FIRST_SETTINGS: &str = r#"{
  "tailnet": "example-tailnet.ts.net",
  "tags": {"server": "tag:drydock-server", "app": "tag:drydock-app"},
  "vultr": {"network": "orchard-net", "os": "Ubuntu 26.04 LTS x64"},
  "defaults": {"region": "ewr", "size": "vc2-1c-2gb"}
}"#;

const OPERATOR_CREATE: &str = "item create --vault drydock";

// A stand-in `op` that keeps a vault, and a runner whose `curl` answers the vendor calls
// with these bodies (`devices` always names one machine).
struct Rig {
    op: FakeOp,
    runner: Runner,
}

fn rig(answers: (&str, &str, &str)) -> Rig {
    rig_with_zones(answers, ZONES)
}

fn rig_with_zones((vpcs, os, token): (&str, &str, &str), zones: &str) -> Rig {
    let op = FakeOp::new(&[]);
    op.script("op", VAULT_OP);
    let curl = op.curl(&[
        ("vpcs", vpcs, 0),
        ("os", os, 0),
        ("token", token, 0),
        ("devices", DEVICES, 0),
        ("zones-1", zones, 0),
    ]);
    let runner = runner_of(&[("DRYDOCK_CURL", &curl), ("DRYDOCK_TOFU", &op.tofu())]);
    Rig { op, runner }
}

fn with_cloudflare() -> FirstStart {
    FirstStart {
        cloudflare: Some(Secret::token("cf_TOKEN-0123.abc".to_owned()).unwrap()),
        ..first()
    }
}

impl Rig {
    // One run of the first start, with the client and store of its own that a run has.
    fn start(&self, report: impl FnOnce(&[Check])) -> Result<Option<()>> {
        self.start_with(&first(), report)
    }

    fn start_with(&self, first: &FirstStart, report: impl FnOnce(&[Check])) -> Result<Option<()>> {
        let store = OnePasswordStore::new(self.op.child());
        first_start(&self.runner, &self.op.child(), &store, first, report)
    }

    // The titles of the items made from a template, in the order they were made.
    fn templated(&self) -> Vec<String> {
        (1..=self.calls())
            .filter(|&n| self.call(n) == OPERATOR_CREATE)
            .map(|n| {
                let template: Value = serde_json::from_str(&self.op.stdin(n)).unwrap();
                template["title"].as_str().unwrap().to_owned()
            })
            .collect()
    }

    // The template the item titled `title` was made from.
    fn template_of(&self, title: &str) -> Value {
        (1..=self.calls())
            .filter(|&n| self.call(n) == OPERATOR_CREATE)
            .map(|n| serde_json::from_str::<Value>(&self.op.stdin(n)).unwrap())
            .find(|template| template["title"] == title)
            .unwrap()
    }

    fn calls(&self) -> u32 {
        self.op
            .recorded("count")
            .map_or(0, |count| count.trim().parse().unwrap())
    }

    fn call(&self, n: u32) -> String {
        self.op.argv(n).unwrap().join(" ")
    }

    // The calls that made an item, in the order they were made.
    fn creates(&self) -> Vec<String> {
        let all = (1..=self.calls()).map(|n| self.call(n));
        all.filter(|call| call.starts_with("item create")).collect()
    }

    fn titles(&self) -> Vec<String> {
        let mut titles = self.op.child().items("drydock").unwrap();
        titles.sort();
        titles
    }

    fn settings(&self) -> Option<Settings> {
        let store = OnePasswordStore::new(self.op.child());
        store.load(&Want::default()).unwrap().settings
    }
}

#[test]
fn a_first_start_on_an_empty_vault_saves_the_settings_then_makes_the_admin_key_and_last_the_operator_item()
 {
    let rig = rig(ACCEPTED);

    let made = rig.start(|_| {});

    assert_eq!(made.unwrap(), Some(()));
    let creates = rig.creates();
    assert_eq!(creates.len(), 3);
    assert!(
        creates[0].starts_with("item create --category Secure Note --title settings "),
        "{creates:?}"
    );
    assert_eq!(
        creates[1],
        "item create --category ssh --title admin key --vault drydock --ssh-generate-key ed25519"
    );
    assert_eq!(creates[2], OPERATOR_CREATE);
    assert_eq!(
        rig.settings(),
        Some(Settings::parse(FIRST_SETTINGS).unwrap())
    );
}

#[test]
fn the_operator_item_holds_the_three_values_it_was_given_and_nothing_else() {
    let rig = rig(ACCEPTED);

    rig.start(|_| {}).unwrap();

    let made = (1..=rig.calls()).find(|&n| rig.call(n) == OPERATOR_CREATE);
    let template: Value = serde_json::from_str(&rig.op.stdin(made.unwrap())).unwrap();
    assert_eq!(
        template,
        json!({
            "title": "operator",
            "category": "SECURE_NOTE",
            "fields": [
                {"label": "vultr api key", "type": "CONCEALED", "value": "vk1"},
                {"label": "tailscale client id", "type": "CONCEALED", "value": "tsid"},
                {"label": "tailscale client secret", "type": "CONCEALED", "value": "tss"},
            ],
        })
    );
}

#[test]
fn a_failed_check_is_reported_and_nothing_is_written() {
    // (case, the answers of the checks, the line that fails)
    let rows = [
        (
            "no such network",
            (r#"{"vpcs":[]}"#, SYSTEMS, TOKEN),
            "Vultr network",
        ),
        (
            "no such system",
            (NETWORKS, r#"{"os":[]}"#, TOKEN),
            "Vultr OS",
        ),
        ("no token", (NETWORKS, SYSTEMS, "no token"), "Tailscale"),
    ];
    for (case, answers, failing) in rows {
        let rig = rig(answers);
        let mut reported = Vec::new();

        let made = rig.start(|lines| reported = lines.to_vec());

        assert_eq!(made.unwrap(), None, "{case}");
        let lines: Vec<_> = reported
            .iter()
            .map(|line| (line.what, line.outcome.is_ok()))
            .collect();
        let want = ["Vultr network", "Vultr OS", "Tailscale"].map(|what| (what, what != failing));
        assert_eq!(lines, want, "{case}");
        assert_eq!(rig.calls(), 0, "{case}");
    }
}

#[test]
fn a_vault_that_holds_the_operator_item_is_refused_and_nothing_is_written() {
    let rig = rig(ACCEPTED);
    rig.start(|_| {}).unwrap();
    let before = rig.calls();

    let again = rig.start(|_| {});

    assert_eq!(
        again.unwrap_err().message,
        "the item \"operator\" is already in vault drydock, so drydock is set up there; to set it up again, delete that item in 1Password first"
    );
    // The one call after the first start is the look at the vault's titles.
    assert_eq!(rig.calls(), before + 1);
    assert_eq!(
        rig.call(before + 1),
        "item list --vault drydock --format json"
    );
}

#[test]
fn a_vault_that_holds_settings_but_no_operator_item_is_completed_by_a_repeat() {
    let rig = rig(ACCEPTED);
    rig.start(|_| {}).unwrap();
    // What a start that stopped before its last write leaves: the settings alone.
    let deleted = std::process::Command::new(rig.op.path())
        .args(["item", "delete", "operator", "--vault", "drydock"])
        .output()
        .unwrap();
    assert!(
        deleted.status.success(),
        "{}",
        String::from_utf8_lossy(&deleted.stderr)
    );

    let made = rig.start(|_| {});

    assert_eq!(made.unwrap(), Some(()));
    assert_eq!(rig.titles(), ["admin key", "operator", "settings"]);
    // The admin key the first attempt made is kept, not made a second time.
    let admin_keys = rig
        .creates()
        .iter()
        .filter(|c| c.contains("--category ssh"))
        .count();
    assert_eq!(admin_keys, 1);
    assert_eq!(
        rig.settings(),
        Some(Settings::parse(FIRST_SETTINGS).unwrap())
    );
}

#[test]
fn a_cloudflare_token_has_its_zones_read_and_the_item_is_made_after_the_admin_key_and_before_the_operator_item()
 {
    let rig = rig(ACCEPTED);
    let mut reported = Vec::new();

    let made = rig.start_with(&with_cloudflare(), |lines| reported = lines.to_vec());

    assert_eq!(made.unwrap(), Some(()));
    assert_eq!(rig.creates().len(), 4);
    assert_eq!(rig.templated(), ["cloudflare", "operator"]);
    assert_eq!(
        rig.titles(),
        ["admin key", "cloudflare", "operator", "settings"]
    );
    let cloudflare = reported.last().unwrap();
    assert_eq!(
        (cloudflare.what, cloudflare.outcome.clone()),
        (
            "Cloudflare",
            Ok("token valid; 1 domain found: example.test".to_owned())
        )
    );
}

#[test]
fn the_cloudflare_item_a_first_start_makes_holds_the_token_and_no_domain_or_account() {
    let rig = rig(ACCEPTED);

    rig.start_with(&with_cloudflare(), |_| {}).unwrap();

    let template = rig.template_of("cloudflare");
    assert_eq!(
        template["fields"],
        serde_json::json!([
            {"label": "cloudflare api token", "type": "CONCEALED", "value": "cf_TOKEN-0123.abc"}
        ])
    );
}

#[test]
fn a_cloudflare_token_that_fails_its_check_ends_the_start_with_the_other_checks_ok_and_nothing_written()
 {
    let no_zone = r#"{"success":true,"result":[],"result_info":{"total_pages":1}}"#;
    let rig = rig_with_zones(ACCEPTED, no_zone);
    let mut reported = Vec::new();

    let made = rig.start_with(&with_cloudflare(), |lines| reported = lines.to_vec());

    assert_eq!(made.unwrap(), None);
    let lines: Vec<_> = reported
        .iter()
        .map(|line| (line.what, line.outcome.is_ok()))
        .collect();
    let want = [
        ("Vultr network", true),
        ("Vultr OS", true),
        ("Tailscale", true),
        ("Cloudflare", false),
    ];
    assert_eq!(lines, want);
    assert_eq!(rig.calls(), 0);
}

#[test]
fn a_cloudflare_item_already_in_the_vault_is_kept_and_not_made_a_second_time() {
    let rig = rig(ACCEPTED);
    rig.start_with(&with_cloudflare(), |_| {}).unwrap();
    // What a start that stopped before its last write leaves: the operator item is missing.
    let deleted = std::process::Command::new(rig.op.path())
        .args(["item", "delete", "operator", "--vault", "drydock"])
        .output()
        .unwrap();
    assert!(deleted.status.success());

    rig.start_with(&with_cloudflare(), |_| {}).unwrap();

    assert_eq!(rig.templated(), ["cloudflare", "operator", "operator"]);
}
