//! The items a person fills in by hand through the stand-in `op`: what the 1Password store reads
//! of `mac <name>` and writes to it, and that an item `personal` an earlier drydock made is
//! ignored.

mod common;
mod support;
#[path = "common/vault.rs"]
mod vault;

use std::process::Command;

use common::FakeOp;
use drydock::model::MacFile;
use drydock::store::{OnePasswordStore, Store, Want};
use drydock_core::types::{MacName, Package, Profile};
use support::{mac_by_hand, personal_by_hand, settings};
use vault::VAULT_OP;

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
fn an_item_personal_an_earlier_drydock_made_is_ignored_by_a_full_load() {
    let rig = rig();
    rig.by_hand(&personal_by_hand(&[
        "git.name[text]=Test One",
        "git.email[text]=test1.example.com",
    ]));

    let held = OnePasswordStore::new(rig.fake.child())
        .load(&Want::default())
        .unwrap();

    assert!(held.servers.is_empty() && held.mac.is_none());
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
