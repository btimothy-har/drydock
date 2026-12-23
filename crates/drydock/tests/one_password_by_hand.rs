//! The items a person fills in by hand, `personal` and `mac <name>`, through the stand-in `op`:
//! what the 1Password store reads of them and writes to them.

mod common;
mod support;
#[path = "common/vault.rs"]
mod vault;

use std::process::Command;

use common::FakeOp;
use drydock::model::{MacFile, Personal};
use drydock::store::{OnePasswordStore, Store, Want};
use drydock_core::types::{MacName, Package, Profile};
use support::{mac_by_hand, personal_by_hand, settings};
use vault::VAULT_OP;

const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAITest test1";

struct Rig {
    fake: FakeOp,
    store: OnePasswordStore,
}

fn rig() -> Rig {
    let fake = FakeOp::new(&[]);
    fake.script("op", VAULT_OP);
    let store = OnePasswordStore::new(fake.child());
    store.load(&Want::default()).unwrap();
    store.save_settings(&settings()).unwrap();
    Rig { fake, store }
}

impl Rig {
    fn calls(&self) -> usize {
        self.fake.recorded("count").unwrap().trim().parse().unwrap()
    }

    fn argv(&self, call: usize) -> Vec<String> {
        let args = self.fake.recorded(&format!("argv.{call}")).unwrap();
        args.lines().map(str::to_owned).collect()
    }

    // What an owner does in 1Password: a call of the stand-in that no store made.
    fn by_hand(&self, args: &[&str]) {
        let out = Command::new(self.fake.path()).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn load(&self) -> drydock::store::Snapshot {
        OnePasswordStore::new(self.fake.child())
            .load(&Want {
                mac: Some(desk1()),
                ..Want::default()
            })
            .unwrap()
    }
}

fn desk1() -> MacName {
    MacName::try_from("desk1".to_owned()).unwrap()
}

#[test]
fn the_item_personal_loads_as_the_person_and_never_as_a_server() {
    let name = "git.name[text]=Test One";
    let email = "git.email[text]=test1@example.com";
    let key = format!("git.signing key[text]={KEY}");
    let refused = |field: &str| {
        format!("the item personal cannot be read: the field {field} of git is not valid")
    };
    // The refusal of the item, then that of its signing key alone.
    type Case<'c> = (
        &'c str,
        Vec<&'c str>,
        Option<&'c str>,
        Option<&'c str>,
        Option<&'c str>,
        (Option<String>, Option<String>),
    );
    let cases: [Case; 5] = [
        (
            "filled in",
            vec![name, email, &key],
            Some("Test One"),
            Some("test1@example.com"),
            Some(KEY),
            (None, None),
        ),
        (
            "no signing key",
            vec![name, email],
            Some("Test One"),
            Some("test1@example.com"),
            None,
            (None, None),
        ),
        (
            "an email left empty",
            vec![name, "git.email[text]="],
            Some("Test One"),
            None,
            None,
            (None, None),
        ),
        (
            "an email mistyped",
            vec![name, "git.email[text]=test1.example.com", &key],
            None,
            None,
            None,
            (Some(refused("email")), None),
        ),
        (
            "a signing key mistyped",
            vec![name, email, "git.signing key[text]=AAAAC3Nza test1"],
            Some("Test One"),
            Some("test1@example.com"),
            None,
            (None, Some(refused("signing key"))),
        ),
    ];
    for (case, fields, name, email, key, refusal) in cases {
        let rig = rig();
        rig.by_hand(&personal_by_hand(&fields));

        let held = rig.store.load(&Want::default()).unwrap();

        let personal = held.personal.unwrap();
        assert_eq!(personal.name.as_ref().map(|n| n.as_str()), name, "{case}");
        assert_eq!(personal.email.as_ref().map(|e| e.as_str()), email, "{case}");
        let signing_key = personal.signing_key.as_ref().map(|k| k.as_str());
        assert_eq!(signing_key, key, "{case}");
        assert_eq!(
            (personal.refused, personal.signing_refused),
            refusal,
            "{case}"
        );
        assert!(held.servers.is_empty(), "{case}");
    }
}

#[test]
fn the_empty_item_personal_is_made_once() {
    let rig = rig();
    let made = rig.calls() + 1;

    rig.store.make_personal().unwrap();
    rig.store.make_personal().unwrap();

    assert_eq!(rig.calls(), made);
    assert_eq!(
        rig.argv(made)[..6],
        [
            "item",
            "create",
            "--category",
            "Secure Note",
            "--title",
            "personal"
        ]
    );
    assert_eq!(rig.load().personal, Some(Personal::default()));
}

#[test]
fn the_item_mac_loads_as_the_macs_record_and_never_as_a_server() {
    let profiles = "machine.profiles[text]=identity, private";
    let packages = "machine.packages[text]=tlaplus";
    let forwards = "private.forwards[text]=localhost:*, 127.0.0.1:5432";
    let refused = |field: &str, section: &str| {
        format!("the item mac desk1 cannot be read: the field {field} of {section} is not valid")
    };
    type Case<'c> = (&'c str, Vec<&'c str>, serde_json::Value, Option<String>);
    let cases: [Case; 5] = [
        (
            "filled in",
            vec![profiles, packages, "private.port[text]=2200", forwards],
            serde_json::json!({
                "profiles": ["identity", "private"],
                "packages": ["tlaplus"],
                "port": 2200,
                "forwards": ["localhost:*", "127.0.0.1:5432"],
            }),
            None,
        ),
        (
            "a port left empty",
            vec![profiles, "private.port[text]="],
            serde_json::json!({ "profiles": ["identity", "private"] }),
            None,
        ),
        (
            "a forward to any host",
            vec![profiles, "private.forwards[text]=*:22"],
            serde_json::json!({}),
            Some(refused("forwards", "private")),
        ),
        (
            "a port out of range",
            vec![profiles, "private.port[text]=70000"],
            serde_json::json!({}),
            Some(refused("port", "private")),
        ),
        (
            "a profile mistyped",
            vec!["machine.profiles[text]=identity, web"],
            serde_json::json!({}),
            Some(refused("profiles", "machine")),
        ),
    ];
    for (case, fields, record, refusal) in cases {
        let rig = rig();
        rig.by_hand(&mac_by_hand("mac desk1", &fields));

        let held = rig.load();

        let mac = held.mac.unwrap();
        assert_eq!(serde_json::to_value(&mac).unwrap(), record, "{case}");
        assert_eq!(mac.refused, refusal, "{case}");
        assert!(held.servers.is_empty(), "{case}");
    }
}

#[test]
fn a_load_that_wants_no_mac_reads_no_mac_item_and_takes_none_for_a_server() {
    let rig = rig();
    rig.by_hand(&mac_by_hand("mac desk1", &["private.port[text]=70000"]));
    rig.by_hand(&mac_by_hand("mac", &["machine.profiles[text]=desk"]));

    let held = rig.store.load(&Want::default()).unwrap();

    assert_eq!(held.mac, None);
    assert!(held.servers.is_empty());
}

#[test]
fn the_macs_record_makes_the_item_mac_once_and_then_edits_it_keeping_the_persons_fields() {
    let rig = rig();
    let made = rig.calls() + 1;

    rig.store
        .write_mac(
            &desk1(),
            &MacFile {
                profiles: vec![Profile::Identity],
                packages: vec![Package::try_from("tlaplus".to_owned()).unwrap()],
                ..MacFile::default()
            },
        )
        .unwrap();
    rig.by_hand(&[
        "item",
        "edit",
        "mac desk1",
        "--vault",
        "drydock",
        "private.port[text]=2200",
        "private.forwards[text]=localhost:*",
    ]);
    let mut held = (rig.store)
        .load(&Want {
            mac: Some(desk1()),
            ..Want::default()
        })
        .unwrap()
        .mac
        .unwrap();
    held.profiles = vec![Profile::Desk];
    held.packages = Vec::new();
    let edited = rig.calls() + 1;
    rig.store.write_mac(&desk1(), &held).unwrap();

    assert_eq!(
        rig.argv(made)[..6],
        [
            "item",
            "create",
            "--category",
            "Secure Note",
            "--title",
            "mac desk1"
        ]
    );
    assert_eq!(rig.argv(edited)[..2], ["item", "edit"]);
    let mac = rig.load().mac.unwrap();
    assert_eq!(
        serde_json::to_value(&mac).unwrap(),
        serde_json::json!({ "profiles": ["desk"], "port": 2200, "forwards": ["localhost:*"] })
    );
}
