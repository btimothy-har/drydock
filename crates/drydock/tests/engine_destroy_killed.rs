//! What a `server destroy` that did not finish leaves, and how the rerun finishes it: a failed
//! apply, a store that cannot forget the server, a process killed in its forget, and the folder
//! of a `server new` that was killed. Over the stand-ins of `server new`.

mod common;
mod engine_rig;
mod support;

use std::fs;

use drydock::engine::event::Ending;
use drydock::engine::plan::{Account, Verb};
use engine_rig::destroy::{NOTHING_LEFT, destroy_orchard, step, tailscale_then_the_item};
use engine_rig::{World, orchard_name, story, what_failed};

const DONE: &str = "start 0, done 0, start 1, done 1, start 2, done 2, Done";
const KILLED_RUN: &str = "the_destroy_a_test_kills";

fn made() -> World {
    World::in_memory().made_for_a_destroy()
}

#[test]
fn a_destroy_whose_apply_failed_is_finished_by_the_rerun() {
    let world = made();
    world.set("apply-fails", "the vendor said no");
    world.destroy();
    world.unset("apply-fails");

    let rerun = world.destroy();

    assert_eq!(story(&rerun.events), DONE);
    assert!(world.row().is_none());
}

#[test]
fn a_store_that_refuses_to_forget_keeps_the_folder_and_says_the_item_is_still_in_1password() {
    let world = made().refusing_forget("1Password said no");

    let ran = world.destroy();

    assert_eq!(ran.ending, Ending::Failed);
    assert_eq!(
        story(&ran.events),
        "start 0, done 0, start 1, done 1, start 2, failed 2, Failed"
    );
    let said = what_failed(&ran.events);
    assert!(said.contains("1Password said no"), "{said}");
    assert!(said.contains("is still in 1Password"), "{said}");
    let folder = world.server_folder();
    assert!(
        said.contains(&format!("the state stays in {}", folder.display())),
        "{said}"
    );
    let kept = fs::read_to_string(folder.join("terraform.tfstate")).unwrap();
    assert!(kept.contains(r#""serial":2"#), "{kept}");
    assert_eq!(world.row().unwrap().state_serial, 1);
}

#[test]
fn a_destroy_killed_after_its_apply_is_finished_by_the_rerun_from_what_it_left() {
    let world = World::over_vault().made_for_a_destroy();
    world.kill_a_destroy_in_its_forget(KILLED_RUN);
    world.set("plan-summary", NOTHING_LEFT);

    let rerun = world.destroy();

    let left = step(
        Account::OnePassword,
        Verb::Record,
        "server: orchard (left by an earlier run)",
    );
    let [machine, item] = tailscale_then_the_item();
    assert_eq!(rerun.plan.steps, [left, machine, item]);
    assert_eq!(story(&rerun.events), DONE);
    assert_eq!(world.applies(), 2, "made once, destroyed once");
    assert_eq!(world.vault_titles(), ["settings"]);
    assert!(!world.server_folder_exists());
}

#[test]
#[ignore = "started, and killed, by the test above"]
fn the_destroy_a_test_kills() {
    World::run_for_the_destroy_that_a_test_kills();
}

#[test]
fn a_destroy_of_a_server_only_a_killed_new_left_in_the_folder_stores_it_first_and_destroys_it() {
    let world = World::in_memory().ready_to_destroy();
    world.leave_a_killed_new();

    let ran = world.destroy();

    let left = "server: orchard (left by an earlier run)";
    assert_eq!(ran.plan.steps[0].target, left);
    assert_eq!(ran.plan.steps[1].verb, Verb::Remove);
    assert_eq!(
        ran.plan.steps[1].undo, None,
        "a destroyed machine does not come back"
    );
    // A run killed before its wait recorded no device, so the machine is left to a person.
    assert_eq!(
        story(&ran.events),
        "start 0, done 0, start 1, done 1, start 2, by hand 2, start 3, done 3, Done"
    );
    assert!(world.row().is_none());
}

#[test]
fn a_record_a_killed_run_left_holding_a_servers_lists_is_read_without_them() {
    let world = World::in_memory().ready_to_destroy();
    world.leave_a_killed_new();
    let path = world.server_folder().join("record.json");
    let mut record: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    record["profiles"] = serde_json::json!(["desk"]);
    record["packages"] = serde_json::json!(["jq"]);
    std::fs::write(&path, record.to_string()).unwrap();

    let ran = world.destroy();

    assert_eq!(
        ran.plan.steps[0].target,
        "server: orchard (left by an earlier run)"
    );
    assert_eq!(ran.ending, Ending::Done);
}

// The store forgot the server and the process died before the folder ended: the folder holds the
// state a destroy ends with, and no row. The rerun has nothing to destroy, and stores nothing.
#[test]
fn a_destroy_killed_between_the_stores_forget_and_the_folders_end_leaves_nothing_to_store() {
    let world = World::in_memory().made_for_a_destroy();
    let row = world.row().unwrap();
    let state = format!(
        r#"{{"serial":2,"lineage":"{}","resources":[]}}"#,
        row.state_lineage
    );
    world.leave(&state, &row.record);
    world.store().forget(&orchard_name()).unwrap();

    let refused = world.engine().plan(&destroy_orchard()).unwrap_err();

    assert_eq!(refused.message, "1Password holds no server named orchard");
    assert!(world.row().is_none());
    assert!(!world.server_folder_exists());
}

// The device a creation is refused for is the one a destroy removes.
#[test]
fn a_destroy_of_a_server_whose_state_holds_no_machine_is_not_refused_for_its_device() {
    let world = World::in_memory().made_for_a_destroy();
    world.store_state_of("[]");

    let plan = world.engine().plan(&destroy_orchard()).unwrap();

    assert_eq!(plan.steps[1..], tailscale_then_the_item());
}
