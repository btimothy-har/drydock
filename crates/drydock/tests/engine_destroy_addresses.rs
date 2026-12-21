//! `server destroy` of a server with apps: the apps' Services and Cloudflare objects go with the
//! server in OpenTofu's one apply, and every login key item drydock made for the server goes
//! with them, the key of an app the record does not hold included. The stand-ins are the rig's.

mod common;
mod engine_rig;
mod support;

use drydock::engine::event::Ending;
use drydock_core::types::AppName;
use engine_rig::destroy::{CLOUDFLARE_TOKEN, destroy_orchard};
use engine_rig::{World, orchard};
use support::server;

// What `tofu plan -destroy` prints when the state holds the machine, the Service of `tally` and
// the tunnel, its route and the DNS record of `lantern`.
const THE_APPS_AND_THE_MACHINE: &str = r#"{"type":"planned_change","change":{"resource":{"addr":"tailscale_service.private[\"tally\"]"},"action":"delete"}}
{"type":"planned_change","change":{"resource":{"addr":"cloudflare_zero_trust_tunnel_cloudflared.public[\"orchard\"]"},"action":"delete"}}
{"type":"planned_change","change":{"resource":{"addr":"cloudflare_zero_trust_tunnel_cloudflared_config.public[\"orchard\"]"},"action":"delete"}}
{"type":"planned_change","change":{"resource":{"addr":"cloudflare_dns_record.public[\"lantern.example.test\"]"},"action":"delete"}}
{"type":"planned_change","change":{"resource":{"addr":"vultr_instance.server"},"action":"delete"}}
{"type":"change_summary","changes":{"add":0,"change":0,"remove":5}}"#;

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

fn calls_since(world: &World, before: usize) -> impl Iterator<Item = String> {
    (before + 1..=world.op_calls()).map(|n| world.recorded(&format!("argv.{n}")))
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
