//! `server destroy` of a server with apps: the apps' Services and Cloudflare objects go with the
//! server in OpenTofu's one apply, and every login key item drydock made for the server goes
//! with them, the key of an app the record does not hold included. The stand-ins are the rig's.

mod common;
mod engine_rig;
mod support;

use std::cell::Cell;

use drydock::engine::event::Ending;
use drydock::engine::plan::{Account, Step, Verb};
use drydock_core::types::AppName;
use engine_rig::destroy::{CLOUDFLARE_TOKEN, NOTHING_LEFT, destroy_orchard, step};
use engine_rig::{World, orchard, story};
use support::server;

// What `tofu plan -destroy` prints when the state holds the machine, the Service of `tally` and
// the tunnel, its route and the DNS record of `lantern`.
const THE_APPS_AND_THE_MACHINE: &str = r#"{"type":"planned_change","change":{"resource":{"addr":"tailscale_service.private[\"tally\"]"},"action":"delete"}}
{"type":"planned_change","change":{"resource":{"addr":"cloudflare_zero_trust_tunnel_cloudflared.public[\"orchard\"]"},"action":"delete"}}
{"type":"planned_change","change":{"resource":{"addr":"cloudflare_zero_trust_tunnel_cloudflared_config.public[\"orchard\"]"},"action":"delete"}}
{"type":"planned_change","change":{"resource":{"addr":"cloudflare_dns_record.public[\"lantern.example.test\"]"},"action":"delete"}}
{"type":"planned_change","change":{"resource":{"addr":"vultr_instance.server"},"action":"delete"}}
{"type":"change_summary","changes":{"add":0,"change":0,"remove":5}}"#;

// What the vault holds once the keys and the item of `orchard` are gone, in the order the
// stand-in sorts titles.
const THE_REST_OF_THE_VAULT: [&str; 5] = [
    "cloudflare",
    "login key orchard tally",
    "login key orchard tally extra",
    "login key pear ledger",
    "settings",
];

// The server `orchard` with the apps `lantern` (public) and `tally` (private), the Cloudflare
// item, and the keys of `lantern` and of `ledger`, an app the record does not hold; and what
// is not the server's: another server's key, an item the owner made with the title of the key of
// `tally`, and a title that only starts like a key.
fn world() -> World {
    let world = World::over_vault().made_for_a_destroy();
    world.give_apps();
    world.put_cloudflare_item();
    for (title, tag) in [
        ("login key orchard lantern", "drydock"),
        ("login key orchard ledger", "drydock"),
        ("login key orchard tally", "owner"),
        ("login key pear ledger", "drydock"),
        ("login key orchard tally extra", "drydock"),
    ] {
        world.put_item(title, tag);
    }
    world.set("plan-summary", THE_APPS_AND_THE_MACHINE);
    world
}

fn rows_of_the_destroy() -> [Step; 7] {
    [
        step(
            Account::Tailscale,
            Verb::Remove,
            "Service \"tally\" (add 0, change 0, destroy 1)",
        ),
        step(
            Account::Cloudflare,
            Verb::Remove,
            "tunnel orchard, the route and DNS record lantern.example.test (add 0, change 0, destroy 3)",
        ),
        step(
            Account::Vultr,
            Verb::Remove,
            "server orchard (add 0, change 0, destroy 1)",
        ),
        step(Account::Tailscale, Verb::Remove, "machine orchard"),
        step(
            Account::OnePassword,
            Verb::Remove,
            "login key pair of lantern",
        ),
        step(
            Account::OnePassword,
            Verb::Remove,
            "login key pair of ledger",
        ),
        step(Account::OnePassword, Verb::Remove, "server orchard"),
    ]
}

// The `op item list` calls made since `before` calls had been.
fn lists_since(world: &World, before: usize) -> usize {
    calls_since(world, before)
        .filter(|call| call.starts_with("item\nlist\n"))
        .count()
}

fn calls_since(world: &World, before: usize) -> impl Iterator<Item = String> {
    (before + 1..=world.op_calls()).map(|n| world.recorded(&format!("argv.{n}")))
}

#[test]
fn a_destroy_plan_shows_the_services_and_the_cloudflare_objects_before_the_machine_and_a_row_for_each_key_the_vault_lists()
 {
    let world = world();
    let before = world.op_calls();

    let plan = world.engine().plan(&destroy_orchard()).unwrap();

    assert_eq!(plan.steps, rows_of_the_destroy());
    // The store's own read lists the vault once, and the keys are one more list.
    assert_eq!(lists_since(&world, before), 2);
}

#[test]
fn a_destroy_plan_writes_nothing_to_the_vault_applies_nothing_and_logs_in_nowhere() {
    let world = world();
    let before = world.op_calls();
    let applies = world.applies();
    let logins = world.recorded("ssh-calls");

    world.engine().plan(&destroy_orchard()).unwrap();

    assert!(
        calls_since(&world, before).all(|call| !call.starts_with("item\ndelete\n")
            && !call.starts_with("item\ncreate\n")
            && !call.starts_with("item\nedit\n")),
        "the plan wrote to the vault"
    );
    assert_eq!(world.applies(), applies);
    assert_eq!(world.recorded("ssh-calls"), logins);
}

#[test]
fn a_destroy_applies_once_for_the_services_the_cloudflare_objects_and_the_machine_then_deletes_the_keys_by_id()
 {
    let world = world();
    let before = world.op_calls();
    let applies = world.applies();

    let ran = world.destroy_with(&world.engine(), &|| false);

    assert_eq!(
        story(&ran.events),
        "start 0, done 0, start 1, done 1, start 2, done 2, start 3, done 3, start 4, done 4, start 5, done 5, start 6, done 6, Done"
    );
    assert_eq!(world.applies() - applies, 1);
    assert_eq!(world.vault_titles(), THE_REST_OF_THE_VAULT);
    let deleted: Vec<String> = calls_since(&world, before)
        .filter_map(|call| call.strip_prefix("item\ndelete\n").map(str::to_owned))
        .collect();
    assert!(
        deleted
            .iter()
            .all(|call| call.lines().next().unwrap().starts_with('i')),
        "{deleted:?}"
    );
    assert_eq!(deleted.len(), 3, "the two keys, then the server's item");
}

#[test]
fn the_cloudflare_token_reaches_only_opentofus_environment() {
    let world = world();

    let ran = world.destroy_with(&world.engine(), &|| false);

    assert!(world.recorded("tofu-env").contains(CLOUDFLARE_TOKEN));
    assert!(!world.recorded("tofu-args").contains(CLOUDFLARE_TOKEN));
    assert!(!format!("{:?}", (&ran.plan, &ran.events)).contains(CLOUDFLARE_TOKEN));
}

#[test]
fn a_plan_of_new_over_a_server_with_apps_gives_opentofu_their_addresses() {
    let world = world();
    let seen = world.recorded("tofu-env").len();

    world.engine().plan(&orchard()).unwrap();

    let env = world.recorded("tofu-env").split_off(seen);
    assert!(env.contains("lantern.example.test"), "{env}");
    assert!(env.contains(&format!("CLOUDFLARE_API_TOKEN={CLOUDFLARE_TOKEN}")));
}

#[test]
fn a_destroy_refuses_a_plan_that_a_key_item_made_since_has_changed() {
    let world = world();
    let engine = world.engine();
    let plan = engine.plan(&destroy_orchard()).unwrap();
    world.put_item("login key orchard wiki", "drydock");
    let applies = world.applies();

    let refused = engine
        .run(&destroy_orchard(), &plan, &mut |_| (), &|| false)
        .unwrap_err();

    assert_eq!(
        refused.message,
        "the plan changed since it was shown: run the same command again"
    );
    assert_eq!(world.applies(), applies);
    assert!(world.row().is_some());
}

#[test]
fn a_destroy_of_a_public_app_without_the_cloudflare_item_is_refused_before_any_tofu_call() {
    let world = World::over_vault().made_for_a_destroy();
    world.give_apps();
    let calls = world.recorded("tofu-args");

    let refused = world.engine().plan(&destroy_orchard()).unwrap_err();

    assert_eq!(
        refused.message,
        "Cloudflare is not set up: there is no item \"cloudflare\" in vault \"drydock\". Add the public address on the drydock screen, in a terminal; nothing was asked or written."
    );
    assert_eq!(world.recorded("tofu-args"), calls);
}

#[test]
fn a_destroy_reads_no_cloudflare_item_when_no_app_is_public() {
    let world = World::over_vault();
    world.put_cloudflare_item();
    let world = world.made_for_a_destroy();
    let mut record = server();
    record
        .apps
        .remove(&AppName::try_from("lantern".to_owned()).unwrap());
    world.give_record(record);
    let before = world.op_calls();

    let ran = world.destroy_with(&world.engine(), &|| false);

    assert_eq!(ran.ending, Ending::Done);
    assert!(
        calls_since(&world, before).all(|call| !call.contains("cloudflare")),
        "the item was read"
    );
}

// Every way a destroy is cut: a stop asked at each of the four steps that ask (the apply's first
// row, the machine, the two keys), or the apply failing. A rerun of the same destroy then
// finishes, leaving no key item of the server.
#[test]
fn a_destroy_cut_anywhere_is_finished_by_running_it_again_and_leaves_no_key_item_of_the_server() {
    let cuts: Vec<Option<usize>> = std::iter::once(None).chain((0..4).map(Some)).collect();
    for cut in cuts {
        let world = world();
        let engine = world.engine();
        let first = world.applies();
        match cut {
            Some(at) => {
                let asked = Cell::new(0);
                let stop = || {
                    asked.set(asked.get() + 1);
                    asked.get() > at
                };
                let ran = world.destroy_with(&engine, &stop);
                assert_eq!(ran.ending, Ending::Stopped, "stopped at {at}");
                if at == 0 {
                    assert_eq!(world.applies(), first, "stopped at {at}: no apply");
                }
            }
            None => {
                world.set("apply-fails", "the vendor said no");
                let ran = world.destroy_with(&engine, &|| false);
                assert_eq!(ran.ending, Ending::Failed);
                world.unset("apply-fails");
            }
        }

        // The apply has emptied the state of what it removed; a cut before it left it all.
        if matches!(cut, Some(at) if at >= 1) {
            world.set("plan-summary", NOTHING_LEFT);
        }
        let applies = world.applies();

        let ran = world.destroy_with(&engine, &|| false);

        if matches!(cut, Some(at) if at >= 1) {
            assert_eq!(
                world.applies(),
                applies,
                "{cut:?}: nothing was left to apply"
            );
        }
        assert_eq!(ran.ending, Ending::Done, "{cut:?}");
        assert_eq!(world.vault_titles(), THE_REST_OF_THE_VAULT, "{cut:?}");
        assert!(world.row().is_none(), "{cut:?}");
    }
}
