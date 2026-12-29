//! The login key pair of an app: the item that holds it is drydock's own, it is made once and
//! found again, and its private half is in nothing a person or a log can read.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use app_rig::{Apps, Fault, KEY_TITLE, NOT_DRYDOCKS, story, tally};
use drydock::engine::event::Ending;
use engine_rig::what_failed;

/// What the private half of every pair the stand-in `op` makes starts with.
const PRIVATE_HALF: &str = "private-half-of-";

#[test]
fn the_pair_of_a_new_app_is_an_ssh_key_item_that_1password_makes_tagged_as_drydocks_own() {
    let apps = Apps::new();

    assert_eq!(apps.add(&tally()).ending(), Ending::Done);

    assert_eq!(apps.key_item("tags").trim_end(), "drydock");
    assert_eq!(apps.key_item("category").trim_end(), "ssh");
    assert!(
        apps.every_argument()
            .contains("--ssh-generate-key\ned25519\n")
    );
    assert!(
        !apps.key_item_has("state"),
        "the private half is in no attachment"
    );
}

#[test]
fn destroying_a_server_takes_the_key_item_of_its_apps_with_it() {
    let apps = Apps::new();
    assert_eq!(apps.add(&tally()).ending(), Ending::Done);
    let world = apps.world.ready_to_destroy();
    let op = world.op_client();
    let engine = world.engine().with_op(&op);

    let ran = world.destroy_with(&engine, &|| false);

    assert_eq!(ran.ending, Ending::Done);
    assert!(!world.vault_titles().contains(&KEY_TITLE.to_owned()));
}

#[test]
fn a_key_item_that_is_held_is_not_made_again_or_changed() {
    let apps = Apps::new();
    apps.fails(Fault::KeyItemAnswerLost);
    assert_eq!(apps.add(&tally()).ending(), Ending::Failed);
    let held = apps.key_item("fields");

    assert_eq!(apps.add(&tally()).ending(), Ending::Done);

    assert_eq!(apps.creates(), 1);
    assert_eq!(apps.key_item("version").trim_end(), "1");
    assert_eq!(apps.key_item("fields"), held);
}

#[test]
fn a_key_item_that_holds_no_public_key_fails_the_add_with_what_to_do() {
    let apps = Apps::new();
    apps.world.put_item(KEY_TITLE, "drydock");

    let went = apps.add(&tally());

    assert_eq!(went.ending(), Ending::Failed);
    assert_eq!(
        story(&went.events),
        "prepare, start 0, failed 0, start 3, done 3, Failed"
    );
    assert_eq!(
        what_failed(&went.events),
        "the item \"login key orchard tally\" holds no public key: delete it in 1Password, then run this again"
    );
}

#[test]
fn a_key_item_the_owner_made_is_not_used_and_the_add_fails_naming_it() {
    let apps = Apps::new();
    apps.world.put_item(KEY_TITLE, "owner");

    let went = apps.add(&tally());

    assert_eq!(went.ending(), Ending::Failed);
    assert_eq!(what_failed(&went.events), NOT_DRYDOCKS);
}

#[test]
fn the_private_half_of_a_key_is_in_no_plan_no_event_no_argument_and_no_error() {
    let rows: [(&str, Option<Fault>); 2] = [
        ("the item is made", None),
        (
            "the answer of the item's creation is lost",
            Some(Fault::KeyItemAnswerLost),
        ),
    ];
    for (given, fault) in rows {
        let apps = Apps::new();
        if let Some(fault) = fault {
            apps.fails(fault);
        }

        let went = apps.add(&tally());

        assert!(apps.key_item("fields").contains(PRIVATE_HALF), "{given}");
        let everything = format!(
            "{:?} {:?} {:?} {}",
            went.plan,
            went.events,
            went.ended,
            apps.every_argument()
        );
        for secret in [PRIVATE_HALF, "private-login-key"] {
            assert!(!everything.contains(secret), "{given}: {secret}");
        }
    }
}
