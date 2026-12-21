//! `server destroy` through 1Password: the calls it makes to the vault, and what it does about
//! the login keys of a server's apps, over the stand-in `op` that keeps a vault.

mod common;
mod engine_rig;
mod support;

use drydock::engine::plan::{Account, Verb};
use engine_rig::destroy::{destroy_orchard, step, tailscale_then_the_item};
use engine_rig::{World, story};

const WITH_APPS_DONE: &str =
    "start 0, done 0, start 1, done 1, start 2, done 2, start 3, done 3, start 4, done 4, Done";

// A server with the apps `lantern` and `tally`, and a vault that holds the login keys drydock made
// for both apps; the owner's own item titled like the key of `tally`; and the key of `lantern` on
// another server `pear`.
fn with_apps() -> World {
    let world = World::over_vault().made_for_a_destroy();
    world.give_apps();
    for (title, tag) in [
        ("login key orchard lantern", "drydock"),
        ("login key orchard tally", "owner"),
        ("login key pear lantern", "drydock"),
    ] {
        world.put_item(title, tag);
    }
    world
}

// The same over the store in memory, for what is refused before anything reaches the vault.
fn in_memory_with_apps() -> World {
    let world = World::in_memory().made_for_a_destroy();
    world.give_apps();
    world
}

#[test]
fn a_destroy_plan_reads_the_vault_in_three_calls() {
    let world = World::over_vault().made_for_a_destroy();
    let before = world.op_calls();

    world.engine().plan(&destroy_orchard()).unwrap();

    assert_eq!(world.op_calls() - before, 3);
}

#[test]
fn a_destroy_plan_of_a_server_with_apps_removes_its_machine_then_each_apps_login_key_then_its_item()
{
    let world = with_apps();
    let op = world.op_client();

    let plan = world
        .engine()
        .with_op(&op)
        .plan(&destroy_orchard())
        .unwrap();

    let [machine, item] = tailscale_then_the_item();
    let expected = [
        step(
            Account::Vultr,
            Verb::Remove,
            "server orchard (add 0, change 0, destroy 1)",
        ),
        machine,
        step(
            Account::OnePassword,
            Verb::Remove,
            "login key pair of lantern",
        ),
        step(
            Account::OnePassword,
            Verb::Remove,
            "login key pair of tally",
        ),
        item,
    ];
    assert_eq!(plan.steps, expected);
}

#[test]
fn a_destroy_deletes_the_login_keys_drydock_made_for_the_apps_and_no_other_item() {
    let world = with_apps();
    let op = world.op_client();

    let ran = world.destroy_with(&world.engine().with_op(&op), &|| false);

    assert_eq!(story(&ran.events), WITH_APPS_DONE);
    // The owner's item titled like the key of `tally`, and another server's key, stay.
    let kept = [
        "login key orchard tally",
        "login key pear lantern",
        "settings",
    ];
    assert_eq!(world.vault_titles(), kept);
}

#[test]
fn a_destroy_whose_apply_failed_deletes_no_login_key() {
    let world = with_apps();
    world.set("apply-fails", "the vendor said no");
    let op = world.op_client();

    let ran = world.destroy_with(&world.engine().with_op(&op), &|| false);

    assert_eq!(
        story(&ran.events),
        "start 0, failed 0, start 4, done 4, Failed"
    );
    assert_eq!(world.vault_titles().len(), 5, "every item is still there");
}

#[test]
fn a_destroy_of_a_server_with_apps_is_refused_when_the_engine_has_no_op_client() {
    let world = in_memory_with_apps();

    let refused = world.engine().plan(&destroy_orchard()).unwrap_err();

    let said = refused.message;
    assert!(
        said.contains("orchard has apps") && said.contains("no op client"),
        "{said}"
    );
}

#[test]
fn a_destroy_with_nothing_left_in_the_state_is_refused_while_vultr_holds_a_server_of_the_name() {
    let world = in_memory_with_apps();
    world.store_state_of("[]");
    world.set(
        "curl-out.instances",
        r#"{"instances":[{"id":"abc-1","label":"orchard"}]}"#,
    );
    let op = world.op_client();

    let refused = world
        .engine()
        .with_op(&op)
        .plan(&destroy_orchard())
        .unwrap_err();

    assert_eq!(
        refused.message,
        "Vultr holds a server labelled orchard (id abc-1), and no state, in 1Password or in the folder, holds it: nothing was deleted. If it is another vault's and in use, finish this vault's destroy by hand: delete the items \"server orchard\", \"login key orchard lantern\", \"login key orchard tally\" from vault drydock in 1Password, and remove orchard in Tailscale's console only if no machine in use is named so. If nothing uses it, remove it in Vultr, then run this again"
    );
}
