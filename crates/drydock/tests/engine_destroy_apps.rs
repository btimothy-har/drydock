//! `server destroy` through 1Password: the calls it makes to the vault, and what it does about
//! the login keys of a server, over the stand-in `op` that keeps a vault.

mod common;
mod engine_rig;
mod support;

use drydock::engine::plan::{Account, Verb};
use engine_rig::destroy::{destroy_orchard, step, tailscale_then_the_item};
use engine_rig::{World, story};

const WITH_KEY_DONE: &str =
    "start 0, done 0, start 1, done 1, start 2, done 2, start 3, done 3, Done";

// A server with the apps `lantern` and `tally`, and a vault that holds the login key drydock made
// for `lantern`; the owner's own item titled like the key of `tally`; and the key of `lantern` on
// another server `pear`.
fn with_apps() -> World {
    let world = World::over_vault().made_for_a_destroy();
    world.give_apps();
    world.put_cloudflare_item();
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
    world.put_cloudflare_item();
    world
}

#[test]
fn a_destroy_plan_reads_the_vault_in_four_calls() {
    let world = World::over_vault().made_for_a_destroy();
    let before = world.op_calls();

    world.engine().plan(&destroy_orchard()).unwrap();

    assert_eq!(world.op_calls() - before, 4);
}

#[test]
fn a_destroy_run_reads_the_vault_in_four_calls_and_deletes_the_servers_item_in_one() {
    let world = World::over_vault().made_for_a_destroy();
    let engine = world.engine();
    let plan = engine.plan(&destroy_orchard()).unwrap();
    let before = world.op_calls();

    engine
        .run(&destroy_orchard(), &plan, &mut |_| (), &|| false)
        .unwrap();

    let calls = world.op_calls();
    assert_eq!(calls - before, 5);
    let last = world.recorded(&format!("argv.{calls}"));
    assert!(last.starts_with("item\ndelete\n"), "{last}");
    assert_eq!(world.vault_titles(), ["settings"]);
}

#[test]
fn a_destroy_plan_of_a_server_with_apps_removes_its_machine_then_each_login_key_then_its_item() {
    let world = with_apps();

    let plan = world.engine().plan(&destroy_orchard()).unwrap();

    let [machine, item] = tailscale_then_the_item();
    let expected = [
        step(
            Account::Vultr,
            Verb::Remove,
            "server: orchard (add 0, change 0, destroy 1)",
        ),
        machine,
        step(Account::OnePassword, Verb::Remove, "ssh key: lantern"),
        item,
    ];
    assert_eq!(plan.steps, expected);
}

#[test]
fn a_destroy_deletes_the_login_keys_drydock_made_for_the_server_and_no_other_item() {
    let world = with_apps();

    let ran = world.destroy_with(&world.engine(), &|| false);

    assert_eq!(story(&ran.events), WITH_KEY_DONE);
    // The owner's item titled like the key of `tally`, and another server's key, stay.
    let kept = [
        "cloudflare",
        "login key orchard tally",
        "login key pear lantern",
        "settings",
    ];
    assert_eq!(world.vault_titles(), kept);
}

#[test]
fn a_destroy_deletes_the_ssh_key_item_and_the_old_note_of_an_app() {
    let world = with_apps();
    world.put_ssh_key("login key orchard lantern");
    let before = world.vault_titles().len();

    let ran = world.destroy_with(&world.engine(), &|| false);

    assert_eq!(story(&ran.events), WITH_KEY_DONE);
    // The two of `lantern`, and the server's own item.
    assert_eq!(world.vault_titles().len(), before - 3);
    assert!(
        !world
            .vault_titles()
            .contains(&"login key orchard lantern".to_owned())
    );
}

#[test]
fn a_destroy_whose_apply_failed_deletes_no_login_key() {
    let world = with_apps();
    world.set("apply-fails", "the vendor said no");

    let ran = world.destroy_with(&world.engine(), &|| false);

    assert_eq!(
        story(&ran.events),
        "start 0, failed 0, start 3, done 3, Failed"
    );
    assert_eq!(world.vault_titles().len(), 6, "every item is still there");
}

#[test]
fn a_destroy_is_refused_when_the_engine_has_no_op_client() {
    let world = World::in_memory().made_for_a_destroy();

    let refused = world
        .engine_without_op()
        .plan(&destroy_orchard())
        .unwrap_err();

    assert_eq!(
        refused.message,
        "this action needs 1Password: the engine was given no op client"
    );
}

// What the state holds when only the Service of `tally` is left of what OpenTofu made.
const ONLY_A_SERVICE: &str = r#"[{"type":"tailscale_service","name":"private"}]"#;

// The record has no app, and the vault holds a key of the server.
fn in_memory_with_a_key_and_no_app() -> World {
    let world = World::in_memory().made_for_a_destroy();
    world.put_item("login key orchard tally", "drydock");
    world
}

// A case, how to make its world, what the state holds, and the key items the refusal names.
type Case = (&'static str, fn() -> World, &'static str, &'static str);

#[test]
fn a_destroy_that_removes_no_machine_is_refused_while_vultr_holds_a_server_of_the_name() {
    let rows: [Case; 3] = [
        (
            "nothing is left, and the record has apps",
            in_memory_with_apps,
            "[]",
            r#""server orchard""#,
        ),
        (
            "nothing is left, and only the vault holds a key of the server",
            in_memory_with_a_key_and_no_app,
            "[]",
            r#""server orchard", "login key orchard tally""#,
        ),
        (
            "only an address is left, and the record has apps",
            in_memory_with_apps,
            ONLY_A_SERVICE,
            r#""server orchard""#,
        ),
    ];
    for (case, world, state, items) in rows {
        let world = world();
        world.store_state_of(state);
        world.set(
            "curl-out.instances",
            r#"{"instances":[{"id":"abc-1","label":"orchard"}]}"#,
        );

        let refused = world.engine().plan(&destroy_orchard()).unwrap_err();

        assert_eq!(
            refused.message,
            format!(
                "Vultr holds a server labelled orchard (id abc-1), and no state, in 1Password or in the folder, holds it: nothing was deleted. If it is another vault's and in use, finish this vault's destroy by hand: delete the items {items} from vault drydock in 1Password, and remove orchard in Tailscale's console only if no machine in use is named so. If nothing uses it, remove it in Vultr, then run this again"
            ),
            "{case}"
        );
    }
}
