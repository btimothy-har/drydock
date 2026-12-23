//! The items a person fills in by hand through the stand-in `op`: that an item `personal` and an
//! item `mac <name>`, which earlier drydocks made, are ignored by a load.

mod common;
mod support;
#[path = "common/vault.rs"]
mod vault;

use std::process::Command;

use common::FakeOp;
use drydock::store::{OnePasswordStore, Store, Want};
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
    // What an owner does in 1Password: a call of the stand-in that no store made.
    fn by_hand(&self, args: &[&str]) {
        let out = Command::new(self.fake.path()).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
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

    assert!(held.servers.is_empty());
}

#[test]
fn an_item_mac_an_earlier_drydock_made_is_ignored_by_a_load_and_never_taken_for_a_server() {
    let rig = rig();
    rig.by_hand(&mac_by_hand("mac desk1", &["private.port[text]=70000"]));
    rig.by_hand(&mac_by_hand("mac", &["machine.profiles[text]=desk"]));

    let held = rig.store.load(&Want::default()).unwrap();

    assert!(held.servers.is_empty() && held.volumes.is_empty());
}
