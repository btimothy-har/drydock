//! What the engine does with a new server after a run that did not end: killed before its apply,
//! after it, while its state was stored, while the folder was removed, or before the host key
//! was written; or a store that refused the write. Each row is the rerun's.

mod common;
mod engine_rig;
mod support;

use std::fs;

use drydock::engine::event::Ending;
use drydock::engine::plan::{Account, Plan, Verb};
use drydock::model::ServerFile;
use drydock::store::Write;
use engine_rig::{
    EDIT_MARKS, NEW_DONE as DONE, ONE_CHANGE, REPLACE_MACHINE, World, half_made, orchard,
    orchard_name, state_text, story, what_failed,
};

const LEFT_BEHIND: &str = "server: orchard (left by an earlier run)";
const KILLED_RUN: &str = "the_run_that_the_kill_test_starts";

fn rows(plan: &Plan) -> Vec<(Account, Verb)> {
    plan.steps.iter().map(|s| (s.account, s.verb)).collect()
}

const NO_MACHINE_CHANGE: [(Account, Verb); 5] = [
    (Account::Tailscale, Verb::Wait),
    (Account::Server, Verb::Check),
    (Account::Server, Verb::Install),
    (Account::Server, Verb::Install),
    (Account::OnePassword, Verb::Record),
];

#[test]
fn a_folder_left_before_the_apply_with_no_state_is_planned_afresh_and_removed() {
    let world = World::in_memory();
    let folder = world.server_folder();
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("terraform.tfplan"), "plan").unwrap();
    fs::write(folder.join("record.json"), support::server().to_json()).unwrap();

    let plan = world.engine().plan(&orchard()).unwrap();

    assert_eq!(
        rows(&plan),
        [
            (Account::Vultr, Verb::Create),
            (Account::Tailscale, Verb::Wait),
            (Account::Server, Verb::Check),
            (Account::Server, Verb::Install),
            (Account::Server, Verb::Install),
            (Account::OnePassword, Verb::Record),
        ]
    );
    assert!(!world.server_folder_exists());
}

#[test]
fn a_state_left_after_the_apply_is_stored_by_the_rerun_when_the_store_holds_nothing_or_an_older_row()
 {
    for (case, forgotten) in [("nothing", true), ("an older row", false)] {
        let (world, record, _) = half_made(World::in_memory());
        let left = world.leave_next_state();
        if forgotten {
            world.store().forget(&orchard_name()).unwrap();
        }

        let ran = world.go(&|| false);

        let first = &ran.plan.steps[0];
        assert_eq!(first.target, LEFT_BEHIND, "{case}");
        assert_eq!(
            (first.account, first.verb),
            (Account::OnePassword, Verb::Record),
            "{case}"
        );
        assert_eq!(story(&ran.events), DONE, "{case}");
        let row = world.row().unwrap();
        assert_eq!(row.state.unwrap().bytes(), left.as_bytes(), "{case}");
        let made = ServerFile {
            making: false,
            ..record
        };
        assert_eq!(row.record, made, "{case}");
        assert_eq!(world.state_like_files(), Vec::<String>::new(), "{case}");
    }
}

// A creation cut after Vultr made the machine but before OpenTofu stored it leaves a state with
// the tailnet key and no instance: the guard against a second machine of the name asks Vultr then,
// and does not when the state holds a managed instance.
#[test]
fn a_state_with_the_key_and_no_instance_is_refused_while_vultr_holds_a_server_of_the_name() {
    // (case, the state's resources, whether the plan is refused)
    let rows = [
        (
            "a key and no instance",
            r#"[{"type":"tailscale_tailnet_key","name":"join","instances":[{}]}]"#,
            true,
        ),
        (
            "a machine entry with no instance",
            r#"[{"mode":"managed","type":"vultr_instance","name":"server","instances":[]}]"#,
            true,
        ),
        (
            "a data source of the machine's kind",
            r#"[{"mode":"data","type":"vultr_instance","name":"server","instances":[{}]}]"#,
            true,
        ),
        (
            "an instance",
            r#"[{"mode":"managed","type":"vultr_instance","name":"server","instances":[{}]}]"#,
            false,
        ),
    ];
    for (case, resources, refused) in rows {
        let (world, _, _) = half_made(World::in_memory());
        world.store_state_of(resources);
        world.set(
            "curl-out.instances",
            r#"{"instances":[{"id":"i-77","label":"orchard"}]}"#,
        );

        let planned = world.engine().plan(&orchard());

        assert_eq!(planned.is_err(), refused, "{case}: {planned:?}");
        if let Err(e) = planned {
            let said = "Vultr already holds a server labelled orchard (id i-77)";
            assert!(e.message.starts_with(said), "{case}: {}", e.message);
        }
    }
}

// A machine of the name that is on the tailnet before the new one is made would answer the wait
// for it: a creation is refused unless a state holds the machine, which a rerun does.
#[test]
fn a_creation_is_refused_while_the_tailnet_lists_a_machine_of_the_name_no_state_holds() {
    const KEY_ONLY: &str = r#"[{"type":"tailscale_tailnet_key","name":"join"}]"#;
    const LISTED: &str =
        r#"{"devices":[{"nodeId":"n1","hostname":"orchard","tags":["tag:drydock-server"]}]}"#;
    // (case, the world, the verb of the plan's first step, or None when it is refused)
    type Make = fn() -> World;
    let rows: [(&str, Make, Option<Verb>); 4] = [
        (
            "no state",
            || {
                let world = World::in_memory();
                world.set("devices-before-apply", LISTED);
                world
            },
            None,
        ),
        (
            "a key and no instance",
            || {
                let (world, _, _) = half_made(World::in_memory());
                world.store_state_of(KEY_ONLY);
                world
            },
            None,
        ),
        (
            "a rerun",
            || half_made(World::in_memory()).0,
            Some(Verb::Wait),
        ),
        (
            "a re-creation of a machine no login reached",
            || {
                let world = World::in_memory();
                world.go_asking_during(0);
                world.set("plan-summary", REPLACE_MACHINE);
                world
            },
            None,
        ),
    ];
    for (case, world, first) in rows {
        let world = world();

        let planned = world.engine().plan(&orchard());

        match (planned, first) {
            (Err(e), None) => {
                let said = "Remove orchard in Tailscale's console";
                assert!(e.message.contains(said), "{case}: {}", e.message);
            }
            (Ok(plan), Some(verb)) => assert_eq!(plan.steps[0].verb, verb, "{case}"),
            (planned, first) => panic!("{case}: {planned:?} against {first:?}"),
        }
    }
}

// The key and the device on record belong to the machine the state no longer holds: the apply that
// makes the machine again voids them, so a run that stops there stores neither, and the rerun
// records the new machine's.
#[test]
fn a_run_that_makes_the_machine_again_forgets_the_old_key_and_device_then_records_the_new_ones() {
    const KEY_ONLY: &str = r#"[{"type":"tailscale_tailnet_key","name":"join"}]"#;
    const CREATE_MACHINE: &str = concat!(
        r#"{"type":"planned_change","change":{"resource":{"addr":"vultr_instance.server"},"action":"create"}}"#,
        "\n",
        r#"{"type":"change_summary","changes":{"add":1,"change":0,"remove":0}}"#,
    );
    const REJOINED: &str =
        r#"{"devices":[{"nodeId":"n2","hostname":"orchard","tags":["tag:drydock-server"]}]}"#;
    let (world, record, _) = half_made(World::in_memory());
    assert!(record.host_key.is_some() && record.device_id.is_some());
    world.store_state_of(KEY_ONLY);
    // The old machine is gone from the tailnet, and the new one shows another key.
    world.unset("applied");
    world.set("curl-out.devices", REJOINED);
    world.set("shows", "AAAAC3second");
    world.set("plan-summary", CREATE_MACHINE);
    world.set("apply-settles", "");

    world.go_asking_during(0);

    let stopped = world.row().unwrap().record;
    assert_eq!((stopped.host_key, stopped.device_id), (None, None));

    let rerun = world.go(&|| false);

    assert_eq!(rerun.ending, Ending::Done);
    assert_eq!(
        world.host_key().as_deref(),
        Some("ssh-ed25519 AAAAC3second")
    );
    let device = world.row().unwrap().record.device_id;
    assert_eq!(device.as_ref().map(|d| d.as_str()), Some("n2"));
}

// An apply that failed after OpenTofu wrote the state again under the serial it was given leaves a
// state the row does not hold; it is stored, and the folder ends, so the rerun finds one state.
#[test]
fn a_failed_apply_that_rewrote_the_state_under_the_same_serial_stores_it() {
    let (world, _, _) = half_made(World::in_memory());
    world.set("plan-summary", ONE_CHANGE);
    world.set("apply-rewrites", "");
    world.set("apply-fails", "the vendor said no");

    let failed = world.go(&|| false);

    assert_eq!(failed.ending, Ending::Failed);
    let stored = world.row().unwrap().state.unwrap();
    assert!(String::from_utf8_lossy(stored.bytes()).contains("rewritten"));
    assert!(!world.server_folder_exists());
    world.unset("apply-rewrites");
    world.unset("apply-fails");

    let rerun = world.go(&|| false);

    assert_eq!(rerun.ending, Ending::Done);
}

// A destroy killed between the store's forget and the folder's end leaves a state that lists no
// resources and a record, with no row: there is nothing in it to store.
#[test]
fn a_state_with_no_resources_and_no_row_is_emptied_and_the_plan_is_a_fresh_servers() {
    let world = World::in_memory();
    let state = r#"{"serial":3,"lineage":"gone","resources":[]}"#;
    world.leave(state, &support::server());
    world.unset("applied"); // the destroy took its machine off the tailnet

    let plan = world.engine().plan(&orchard()).unwrap();

    assert_eq!(
        rows(&plan),
        [
            (Account::Vultr, Verb::Create),
            (Account::Tailscale, Verb::Wait),
            (Account::Server, Verb::Check),
            (Account::Server, Verb::Install),
            (Account::Server, Verb::Install),
            (Account::OnePassword, Verb::Record),
        ]
    );
    assert!(!world.server_folder().join("terraform.tfstate").exists());
    assert!(world.row().is_none());
}

// The folder is keyed by the server's name alone, so the vault of the run that left a state in
// it is written beside it, by id (two accounts may each have a vault of one name): another
// vault's run would store that state in its own item and the first vault would have lost its
// only copy.
#[test]
fn a_state_left_by_a_run_of_another_vault_is_refused_and_left_as_it_was() {
    let world = World::in_memory().refusing_writes("1Password said no");
    world.go(&|| false);
    let state = world.server_folder().join("terraform.tfstate");
    let left = fs::read_to_string(&state).unwrap();

    let world = world.under_another_vault();
    let refused = world.engine().plan(&orchard()).unwrap_err();

    assert_eq!(
        refused.message,
        format!(
            "{} holds what a run under vault id vault-a left, and this run is under vault id vault-b: move the folder aside, then run this again",
            world.server_folder().display()
        )
    );
    assert_eq!(fs::read_to_string(state).unwrap(), left);
    assert!(world.row().is_none());
}

// A refusal leaves what it refused exactly as it was: a folder with only a record has no state
// for the folder's end to keep, and must not be removed with the message that tells the person
// to move it aside.
#[test]
fn a_folder_with_only_a_record_of_another_vault_is_refused_and_left_as_it_was() {
    let world = World::in_memory();
    let folder = world.server_folder();
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("record.json"), support::server().to_json()).unwrap();
    fs::write(folder.join("vault"), "vault-a").unwrap();

    let world = world.under_another_vault();
    let refused = world.engine().plan(&orchard()).unwrap_err();

    assert!(
        refused.message.contains("move the folder aside"),
        "{refused:?}"
    );
    assert_eq!(
        fs::read_to_string(folder.join("record.json")).unwrap(),
        support::server().to_json()
    );
    assert_eq!(fs::read_to_string(folder.join("vault")).unwrap(), "vault-a");
}

// A folder marked with no id could not be told from another vault's: the run is refused before
// the folder is made.
#[test]
fn an_operator_item_that_names_no_vault_id_is_refused_before_the_folder_is_made() {
    let world = World::in_memory().under_a_vault_without_an_id();

    let refused = world.engine().plan(&orchard()).unwrap_err();

    assert_eq!(
        refused.message,
        "op did not give the id of vault drydock, which drydock marks its folders with"
    );
    assert!(!world.server_folder_exists());
}

#[test]
fn a_folder_with_no_mark_or_with_nothing_in_it_is_taken_by_the_run_of_any_vault() {
    // A folder made by hand has no mark, and one with only a mark holds nothing to lose.
    for (case, state, mark) in [
        ("a state and no mark", true, None),
        (
            "another vault's mark and nothing else",
            false,
            Some("elsewhere"),
        ),
    ] {
        let (world, _, _) = half_made(World::in_memory());
        if state {
            world.leave_next_state();
        } else {
            fs::create_dir_all(world.server_folder()).unwrap();
        }
        if let Some(vault) = mark {
            fs::write(world.server_folder().join("vault"), vault).unwrap();
        }

        let planned = world.engine().plan(&orchard());

        assert!(planned.is_ok(), "{case}: {planned:?}");
    }
}

// A folder that outlived a later store write holds an older state; OpenTofu must read the
// store's, and the folder must not stay behind as if it held something the store lacks.
#[test]
fn a_folder_left_holding_an_older_state_than_the_stores_is_given_the_stores_and_removed() {
    let (world, record, lineage) = half_made(World::in_memory());
    world.leave(&state_text(0, &lineage, "stale"), &record);

    world.engine().plan(&orchard()).unwrap();

    assert!(!world.server_folder_exists());
}

#[test]
fn a_write_the_store_refuses_keeps_the_folder_with_its_state_and_says_so() {
    let world = World::in_memory().refusing_writes("1Password said no");

    let ran = world.go(&|| false);

    let said = what_failed(&ran.events);
    assert_eq!(ran.ending, Ending::Failed);
    assert!(said.contains("1Password said no"), "{said}");
    assert!(
        said.contains(&format!(
            "the state stays in {}",
            world.server_folder().display()
        )),
        "{said}"
    );
    let kept = fs::read_to_string(world.server_folder().join("terraform.tfstate")).unwrap();
    assert!(kept.contains(r#""serial":1"#), "{kept}");
    assert!(world.row().is_none());
}

// The plan the rerun shows and the one it makes after the leftover is stored must word a step
// the same way, or it refuses its own rest.
#[test]
fn the_rerun_after_a_write_the_store_refused_goes_on_to_the_changes_opentofu_still_has() {
    let world = World::in_memory().refusing_writes("1Password said no");
    world.set("plan-summary", ONE_CHANGE);
    world.go(&|| false);
    world.mend();

    let ran = world.go(&|| false);

    assert_eq!(ran.plan.steps[0].target, LEFT_BEHIND);
    assert_eq!(
        story(&ran.events),
        "start 0, done 0, start 1, done 1, start 2, done 2, start 3, done 3, start 4, done 4, start 5, done 5, start 6, done 6, Done"
    );
    assert_eq!(world.row().unwrap().state_serial, 2);
}

#[test]
fn a_folder_left_holding_the_state_the_store_holds_is_no_leftover_and_is_removed() {
    let (world, record, _) = half_made(World::in_memory());
    let held = world.row().unwrap().state.unwrap();
    world.leave(std::str::from_utf8(held.bytes()).unwrap(), &record);

    let plan = world.engine().plan(&orchard()).unwrap();

    assert_eq!(rows(&plan), NO_MACHINE_CHANGE);
    assert!(!world.server_folder_exists());
}

#[test]
fn a_rerun_of_a_server_stored_without_its_host_key_waits_logs_in_and_writes_the_key() {
    let (world, mut record, _) = half_made(World::in_memory());
    record.host_key = None;
    let write = Write {
        server: orchard_name(),
        record,
        state: None,
    };
    world.store().write(write).unwrap();

    let ran = world.go(&|| false);

    assert_eq!(rows(&ran.plan), NO_MACHINE_CHANGE);
    assert_eq!(ran.plan.steps[1].target, "admin login");
    assert_eq!(ran.ending, Ending::Done);
    assert_eq!(world.applies(), 1, "the machine is not made again");
    assert_eq!(world.host_key().as_deref(), Some("ssh-ed25519 AAAAC3first"));
}

#[test]
fn a_run_stores_the_folders_state_in_an_item_whose_marks_and_attachment_disagree_and_repairs_it() {
    let (world, record, lineage) = half_made(World::over_vault());
    world.by_hand(&EDIT_MARKS);
    let left = state_text(9, &lineage, "left");
    world.leave(&left, &record);

    let ran = world.go(&|| false);

    assert_eq!(ran.ending, Ending::Done);
    let row = world.row().unwrap();
    let state = row.state.expect("the attachment matches the marks again");
    assert_eq!((row.state_serial, state.serial()), (9, 9));
    assert_eq!(state.bytes(), left.as_bytes());
    assert!(!world.server_folder_exists());
}

// The marks say serial 1, the folder holds serial 6, and an owner has put another attachment in
// the item. A repair writes the folder's state over the item's, so it must not take the place of
// one that is newer than the folder's.
#[test]
fn a_repair_never_replaces_an_attachment_of_the_lineage_that_is_newer_than_the_folders_state() {
    // (case, attachment, whether the run is refused)
    let rows = [
        ("a newer one of the lineage", Some((7, "")), true),
        ("an older one of the lineage", Some((3, "")), false),
        ("a newer one of another lineage", Some((7, "other")), false),
        ("one that is no state", None, false),
    ];
    for (case, attachment, refused) in rows {
        let (world, record, lineage) = half_made(World::over_vault());
        let left = state_text(6, &lineage, "left");
        world.leave(&left, &record);
        let text = match attachment {
            Some((serial, other)) => state_text(
                serial,
                if other.is_empty() { &lineage } else { other },
                "by hand",
            ),
            None => "not a state".to_owned(),
        };
        world.replace_attachment(&text);

        let planned = world.engine().plan(&orchard());

        assert_eq!(planned.is_err(), refused, "{case}: {planned:?}");
        if let Err(e) = planned {
            assert!(
                e.message.contains("has serial 7, newer than the serial 6"),
                "{case}: {}",
                e.message
            );
            let kept = fs::read_to_string(world.server_folder().join("terraform.tfstate"));
            assert_eq!(kept.unwrap(), left, "{case}");
        }
    }
}

#[test]
fn a_run_killed_while_its_state_is_written_to_1password_is_finished_by_the_next_run() {
    let world = World::over_vault();
    world.kill_a_run_in_its_state_write(KILLED_RUN);

    let ran = world.go(&|| false);

    assert_eq!(ran.plan.steps[0].target, LEFT_BEHIND);
    assert_eq!(ran.ending, Ending::Done);
    assert_eq!(world.row().unwrap().state_serial, 1);
    assert_eq!(world.applies(), 1, "the machine is not made again");
    assert_eq!(world.state_like_files(), Vec::<String>::new());
}

// The run the test above kills, in a process of its own; it is not a test of its own.
#[test]
#[ignore = "started, and killed, by the test above"]
fn the_run_that_the_kill_test_starts() {
    World::run_for_the_test_that_kills_it();
}
