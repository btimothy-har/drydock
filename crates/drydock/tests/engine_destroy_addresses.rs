//! `server destroy` of a server with apps: the apps' Services and Cloudflare objects go with the
//! server in OpenTofu's one apply, and every login key item drydock made for the server goes
//! with them, the key of an app the record does not hold included. The stand-ins are the rig's.

mod common;
mod engine_rig;
mod support;

use std::cell::Cell;
use std::io::Cursor;
use std::time::{Duration, Instant};

use common::runner_of;
use drydock::commands::server::{drive, parse};
use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::{Account, Step, Verb};
use drydock::model::ServerFile;
use drydock_core::error::Error;
use drydock_core::types::AppName;
use engine_rig::destroy::{CLOUDFLARE_TOKEN, NOTHING_LEFT, destroy_orchard, step};
use engine_rig::{Ran, World, orchard, story};
use support::server;

// What `tofu plan -destroy` prints when the state holds the machine, the Service of `tally` and
// the tunnel, its route and the DNS record of `lantern`.
const THE_APPS_AND_THE_MACHINE: &str = r#"{"type":"planned_change","change":{"resource":{"addr":"tailscale_service.private[\"tally\"]"},"action":"delete"}}
{"type":"planned_change","change":{"resource":{"addr":"cloudflare_zero_trust_tunnel_cloudflared.public[\"orchard\"]"},"action":"delete"}}
{"type":"planned_change","change":{"resource":{"addr":"cloudflare_zero_trust_tunnel_cloudflared_config.public[\"orchard\"]"},"action":"delete"}}
{"type":"planned_change","change":{"resource":{"addr":"cloudflare_dns_record.public[\"lantern.example.test\"]"},"action":"delete"}}
{"type":"planned_change","change":{"resource":{"addr":"vultr_instance.server"},"action":"delete"}}
{"type":"change_summary","changes":{"add":0,"change":0,"remove":5}}"#;

// What `tofu plan` prints when the state holds the tunnel of `orchard` and the plan replaces it.
const REPLACES_THE_TUNNEL: &str = r#"{"type":"planned_change","change":{"resource":{"addr":"cloudflare_zero_trust_tunnel_cloudflared.public[\"orchard\"]"},"action":"replace"}}
{"type":"change_summary","changes":{"add":1,"change":0,"remove":1}}"#;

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

// `world` for a server whose first run did not end, which a `server new` plans over.
fn being_made() -> World {
    let world = world();
    let record = world.row().unwrap().record;
    world.give_record(ServerFile {
        making: true,
        ..record
    });
    world
}

fn rows_of_the_destroy() -> [Step; 8] {
    [
        step(Account::Server, Verb::Remove, "tunnel: connector"),
        step(
            Account::Tailscale,
            Verb::Remove,
            "private address: tally (add 0, change 0, destroy 1)",
        ),
        step(
            Account::Cloudflare,
            Verb::Remove,
            "address: lantern.example.test (add 0, change 0, destroy 3)",
        ),
        step(
            Account::Vultr,
            Verb::Remove,
            "server: orchard (add 0, change 0, destroy 1)",
        ),
        step(Account::Tailscale, Verb::Remove, "machine: orchard"),
        step(Account::OnePassword, Verb::Remove, "ssh key: lantern"),
        step(Account::OnePassword, Verb::Remove, "ssh key: ledger"),
        step(Account::OnePassword, Verb::Remove, "server: orchard"),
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

fn failure_of(ran: &Ran) -> String {
    ran.events
        .iter()
        .find_map(|event| match event {
            Event::StepFailed { message, .. } => Some(message.clone()),
            _ => None,
        })
        .expect("a step failed")
}

fn notes_of(ran: &Ran) -> Vec<&String> {
    ran.events
        .iter()
        .filter_map(|event| match event {
            Event::Note { message } => Some(message),
            _ => None,
        })
        .collect()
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
        "start 0, done 0, start 1, done 1, start 2, done 2, start 3, done 3, start 4, done 4, start 5, done 5, start 6, done 6, start 7, done 7, Done"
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
    let args = world.recorded("tofu-args");
    assert!(
        args.lines()
            .filter(|l| l.starts_with("plan "))
            .all(|l| !l.contains("-target=")),
        "a destroy's plan is of the whole description: {args}"
    );
}

#[test]
fn a_destroy_asks_the_server_to_stop_the_tunnel_connector_once_before_the_one_apply() {
    let world = world();
    let before = world.applies();

    let ran = world.destroy_with(&world.engine(), &|| false);

    // The server's stand-in notes how many applies had run when it was asked to stop it.
    assert_eq!(world.recorded("stops-after-applies"), format!("{before}\n"));
    assert_eq!(world.applies() - before, 1);
    let calls = world.recorded("ssh-calls");
    let stops: Vec<&str> = calls
        .lines()
        .filter(|c| c.contains("stop-tunnel"))
        .collect();
    assert!(
        matches!(stops.as_slice(), [stop] if stop.contains("admin@orchard.")),
        "{stops:?}"
    );
    assert!(
        !notes_of(&ran).iter().any(|note| note.contains("connector")),
        "a stop that went well says nothing"
    );
}

#[test]
fn a_connector_that_cannot_be_stopped_is_a_note_and_the_destroy_goes_on() {
    let rows = [
        ("the server refuses the command", "stop-fails"),
        ("the server does not answer", "stop-hangs"),
    ];
    for (case, knob) in rows {
        let world = world();
        world.set(knob, "");
        let before = world.applies();
        let mut engine = world.engine();
        engine.connector_window = Duration::from_millis(500);
        let begun = Instant::now();

        let ran = world.destroy_with(&engine, &|| false);

        assert_eq!(ran.ending, Ending::Done, "{case}");
        let said = notes_of(&ran);
        assert!(
            said.iter()
                .any(|note| note.starts_with("the tunnel connector was not stopped (")),
            "{case}: {said:?}"
        );
        // The stand-in's own stop was the call that failed, not a login before it.
        assert_eq!(
            world.recorded("stops-after-applies"),
            format!("{before}\n"),
            "{case}"
        );
        assert_eq!(world.applies() - before, 1, "{case}");
        // The stand-in would wait thirty seconds: the window gave it up.
        assert!(begun.elapsed() < Duration::from_secs(20), "{case}");
    }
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
    let world = being_made();
    let seen = world.recorded("tofu-env").len();

    world.engine().plan(&orchard()).unwrap();

    let env = world.recorded("tofu-env").split_off(seen);
    assert!(env.contains("lantern.example.test"), "{env}");
    assert!(env.contains(&format!("CLOUDFLARE_API_TOKEN={CLOUDFLARE_TOKEN}")));
}

#[test]
fn a_plan_of_new_that_replaces_the_tunnel_has_no_connector_row() {
    let world = being_made();
    world.set("plan-summary", REPLACES_THE_TUNNEL);

    let plan = world.engine().plan(&orchard()).unwrap();

    assert!(plan.steps.iter().all(|step| !step.stops_the_connector()));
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
        "Cloudflare is not set up: there is no item \"cloudflare\" in vault \"drydock\". Set it up on the drydock screen, in a terminal (Enter on the Cloudflare row); nothing was asked or written."
    );
    assert_eq!(world.recorded("tofu-args"), calls);
}

#[test]
fn a_destroy_of_a_public_app_while_cloudflare_does_not_answer_is_refused_before_any_tofu_call() {
    let world = World::over_vault();
    world.put_cloudflare_item();
    let world = world.made_for_a_destroy();
    world.give_apps();
    world.unset("curl-out.zones-1");
    let calls = world.recorded("tofu-args");

    let refused = world.engine().plan(&destroy_orchard()).unwrap_err();

    assert_eq!(
        refused.message,
        "Cloudflare refused the token or did not answer: check that it is an active API token with zone read, and that this Mac is online"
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

#[test]
fn a_connected_tunnel_that_cloudflare_will_not_delete_is_told_with_what_the_state_still_holds() {
    let world = world();
    world.set(
        "apply-fails",
        "failed to delete the tunnel (code 1022): it has active connections",
    );

    let ran = world.destroy_with(&world.engine(), &|| false);

    assert_eq!(ran.ending, Ending::Failed);
    assert_eq!(
        failure_of(&ran),
        "Cloudflare still saw the tunnel connected, so it did not delete the tunnel. The failure was: \"tofu apply failed: failed to delete the tunnel (code 1022): it has active connections\". What the state still holds of this destroy: private address: tally (add 0, change 0, destroy 1); address: lantern.example.test (add 0, change 0, destroy 3); server: orchard (add 0, change 0, destroy 1). Everything else the apply was to remove is gone; the login keys and the machine were not touched. Run the same destroy again: it removes what is left."
    );
    assert_eq!(world.vault_titles().len(), 8, "no key item is deleted");
}

#[test]
fn the_advice_for_a_connected_tunnel_is_given_only_for_cloudflares_code_on_the_tunnel() {
    let rows = [
        (
            "the tunnel named with a capital",
            "error deleting Cloudflare Tunnel: cannot delete (1022)",
            true,
        ),
        (
            "the code ending the sentence",
            "tunnel delete: error 1022.",
            true,
        ),
        (
            "a part of a tunnel's id",
            "failed to delete the tunnel a1b2c3d4-1022-4e5f-8a9b-0c1d2e3f4a5b: permission denied",
            false,
        ),
        (
            "digits inside an account id",
            "failed to delete the tunnel in account ab1022cd: permission denied",
            false,
        ),
        (
            "a longer number",
            "failed to delete the tunnel: code 10220",
            false,
        ),
        (
            "a word joined to the digits by an underscore",
            "failed to delete the tunnel tunnel_1022: permission denied",
            false,
        ),
        (
            "the code of another object",
            "failed to update the record (code 1022): it is locked",
            false,
        ),
    ];

    for (case, said, advised) in rows {
        let world = world();
        world.set("apply-fails", said);

        let ran = world.destroy_with(&world.engine(), &|| false);

        let told = failure_of(&ran);
        assert_eq!(
            told.starts_with("Cloudflare still saw the tunnel connected"),
            advised,
            "{case}: {told}"
        );
        if !advised {
            assert_eq!(told, format!("tofu apply failed: {said}"), "{case}");
        }
    }
}

#[test]
fn a_connected_tunnel_whose_leftovers_cannot_be_read_is_told_with_the_reason() {
    let world = world();
    world.apply_fails_and_plans_fail_after_it("the tunnel has connections: code 1022");

    let ran = world.destroy_with(&world.engine(), &|| false);

    let said = failure_of(&ran);
    assert!(
        said.starts_with("Cloudflare still saw the tunnel connected, so it did not delete the tunnel. The failure was: \"tofu apply failed: the tunnel has connections: code 1022\". What is left could not be read ("),
        "{said}"
    );
    assert!(
        said.ends_with("). Run the same destroy again: it removes what is left."),
        "{said}"
    );
}

#[test]
fn another_failure_of_the_apply_keeps_the_words_of_opentofu() {
    let world = world();
    world.set("apply-fails", "the vendor said no");

    let ran = world.destroy_with(&world.engine(), &|| false);

    assert_eq!(failure_of(&ran), "tofu apply failed: the vendor said no");
}

// Every way a destroy is cut: a stop asked at each of the five steps that ask (the connector's
// stop, the apply's first row, the machine, the two keys), or the apply failing. A rerun of the
// same destroy then finishes, leaving no key item of the server, and stops the connector again
// only while the state still holds the tunnel.
#[test]
fn a_destroy_cut_anywhere_is_finished_by_running_it_again_and_leaves_no_key_item_of_the_server() {
    let cuts: Vec<Option<usize>> = std::iter::once(None).chain((0..5).map(Some)).collect();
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
                if at <= 1 {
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
        if matches!(cut, Some(at) if at >= 2) {
            world.set("plan-summary", NOTHING_LEFT);
        }
        let applies = world.applies();

        let ran = world.destroy_with(&engine, &|| false);

        if matches!(cut, Some(at) if at >= 2) {
            assert_eq!(
                world.applies(),
                applies,
                "{cut:?}: nothing was left to apply"
            );
        }
        let stops = world.recorded("stops-after-applies").lines().count();
        let tunnel_gone = matches!(cut, Some(at) if at >= 2);
        let expected = if cut == Some(0) || tunnel_gone { 1 } else { 2 };
        assert_eq!(stops, expected, "{cut:?}");

        assert_eq!(ran.ending, Ending::Done, "{cut:?}");
        assert_eq!(world.vault_titles(), THE_REST_OF_THE_VAULT, "{cut:?}");
        assert!(world.row().is_none(), "{cut:?}");
    }
}

// What `drydock server destroy orchard <flags>` printed and returned, no terminal.
fn command(world: &World, flags: &str) -> (String, Result<(), Error>) {
    let line = format!("destroy orchard {flags}");
    let request = parse(
        &line
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let mut out = Vec::new();
    let done = drive(
        &request,
        &runner_of(&[]),
        &world.engine(),
        false,
        &mut Cursor::new(""),
        &mut out,
    );
    (String::from_utf8(out).unwrap(), done)
}

#[test]
fn the_destroy_command_prints_the_connector_row_and_the_address_rows_before_the_machine() {
    let (out, done) = command(&world(), "--dry-run");

    assert_eq!(done, Ok(()));
    let rows = "Remove server orchard (sgp, vc2-1c-2gb)\n\
        1. orchard remove tunnel: connector\n\
        2. Tailscale remove private address: tally (add 0, change 0, destroy 1)\n\
        3. Cloudflare remove address: lantern.example.test (add 0, change 0, destroy 3)\n\
        4. Vultr remove server: orchard (add 0, change 0, destroy 1)\n\
        5. Tailscale remove machine: orchard\n\
        6. 1Password remove ssh key: lantern\n\
        7. 1Password remove ssh key: ledger\n\
        8. 1Password remove server: orchard\n";
    assert_eq!(out, rows);
}

#[test]
fn the_destroy_command_refuses_a_public_app_with_no_cloudflare_item_asking_and_writing_nothing() {
    let world = World::over_vault().made_for_a_destroy();
    world.give_apps();
    let calls = world.recorded("tofu-args");

    let (out, done) = command(&world, "--yes");

    let refused = "Cloudflare is not set up: there is no item \"cloudflare\" in vault \"drydock\". Set it up on the drydock screen, in a terminal (Enter on the Cloudflare row); nothing was asked or written.";
    assert_eq!((out.as_str(), done), ("", Err(Error::failure(refused))));
    assert_eq!(world.recorded("tofu-args"), calls);
    assert!(world.row().is_some());
}
