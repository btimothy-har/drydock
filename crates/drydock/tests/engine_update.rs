//! `server update` as the engine does it: what it applies in place to a made server, that it
//! leaves an app's address to the app actions, that it has nothing to do when nothing differs, and
//! what it refuses before touching anything. Stand-ins for `tofu`, `ssh` and `curl`; no account
//! is read, no machine made.

mod common;
mod engine_rig;
mod support;

use std::fs;

use drydock::engine::Action;
use drydock::engine::plan::{Account, Plan, Step, Verb};
use engine_rig::volume::{holding_data_on, with_orchard};
use engine_rig::{
    ONE_CHANGE, REPLACE_MACHINE, World, half_made, made, orchard_name, state_text, story,
};

// What `tofu plan` prints when the plan changes the Service of `tally`, an app's address.
const CHANGES_AN_ADDRESS: &str = concat!(
    r#"{"type":"planned_change","change":{"resource":{"addr":"tailscale_service.private[\"tally\"]"},"action":"update"}}"#,
    "\n",
    r#"{"type":"change_summary","changes":{"add":0,"change":1,"remove":0}}"#,
);

const NO_CHANGE: &str = r#"{"type":"change_summary","changes":{"add":0,"change":0,"remove":0}}"#;

// What `tofu plan` prints when it only creates the join key: no address, not the machine.
const CREATES_THE_JOIN_KEY: &str = concat!(
    r#"{"type":"planned_change","change":{"resource":{"addr":"tailscale_tailnet_key.join"},"action":"create"}}"#,
    "\n",
    r#"{"type":"change_summary","changes":{"add":1,"change":0,"remove":0}}"#,
);

// What `tofu plan` prints when it changes an object of the recipe that the update does not know,
// after an app's address that it does know.
const CHANGES_A_FIREWALL: &str = concat!(
    r#"{"type":"planned_change","change":{"resource":{"addr":"tailscale_service.private[\"tally\"]"},"action":"update"}}"#,
    "\n",
    r#"{"type":"planned_change","change":{"resource":{"addr":"vultr_firewall_group.server"},"action":"create"}}"#,
    "\n",
    r#"{"type":"change_summary","changes":{"add":1,"change":1,"remove":0}}"#,
);

// What `tofu plan` prints when it changes the machine in place.
const CHANGES_THE_MACHINE: &str = concat!(
    r#"{"type":"planned_change","change":{"resource":{"addr":"vultr_instance.server"},"action":"update"}}"#,
    "\n",
    r#"{"type":"change_summary","changes":{"add":0,"change":1,"remove":0}}"#,
);

fn update() -> Action {
    Action::Update {
        name: orchard_name(),
    }
}

fn rows(plan: &Plan) -> Vec<(Account, Verb)> {
    plan.steps.iter().map(|s| (s.account, s.verb)).collect()
}

// Every file of the server's folder with its text, which a refusal must leave as it was.
fn folder_of(world: &World) -> Vec<(String, String)> {
    let mut files: Vec<_> = fs::read_dir(world.server_folder())
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, fs::read_to_string(&path).unwrap())
        })
        .collect();
    files.sort();
    files
}

#[test]
fn a_difference_in_place_is_applied_to_a_made_server_which_keeps_its_machine() {
    let (world, record, _) = made(World::in_memory());
    world.set("plan-summary", CHANGES_THE_MACHINE);

    let ran = world.go_with(&update(), &|| false);

    assert_eq!(ran.plan.title, "Update server orchard (sgp, vc2-1c-2gb)");
    assert_eq!(
        rows(&ran.plan),
        [
            (Account::Vultr, Verb::Change),
            (Account::OnePassword, Verb::Record)
        ]
    );
    assert_eq!(story(&ran.events), "start 0, done 0, start 1, done 1, Done");
    let row = world.row().unwrap();
    assert_eq!(row.state_serial, 2, "the state OpenTofu wrote");
    assert_eq!(row.record, record, "the host key and the device are kept");
    assert!(!world.server_folder_exists());
}

#[test]
fn the_row_of_an_update_says_change_whatever_the_plan_does_to_the_object() {
    let (world, _, _) = made(World::in_memory());
    world.set("plan-summary", CREATES_THE_JOIN_KEY);

    let plan = world.engine().plan(&update()).unwrap();

    assert_eq!(
        rows(&plan),
        [
            (Account::Vultr, Verb::Change),
            (Account::OnePassword, Verb::Record)
        ]
    );
}

#[test]
fn an_update_of_a_server_holding_a_volume_changes_in_place_and_leaves_the_volume_alone() {
    let world = holding_data_on(with_orchard());
    world.set("plan-summary", ONE_CHANGE);
    let record = world.row().unwrap().record;
    let volume = world.data_row().unwrap();

    let ran = world.go_with(&update(), &|| false);

    assert_eq!(
        rows(&ran.plan),
        [
            (Account::Vultr, Verb::Change),
            (Account::OnePassword, Verb::Record)
        ]
    );
    assert_eq!(story(&ran.events), "start 0, done 0, start 1, done 1, Done");
    assert_eq!(world.row().unwrap().record, record);
    let after = world.data_row().unwrap();
    assert_eq!(
        (after.record, after.state_serial, after.version),
        (volume.record, volume.state_serial, volume.version)
    );
}

#[test]
fn a_made_server_with_nothing_to_change_has_a_plan_of_no_steps_and_a_run_that_writes_nothing() {
    let (world, _, _) = made(World::in_memory());
    let written = world.row().unwrap().version;

    let ran = world.go_with(&update(), &|| false);

    assert!(ran.plan.steps.is_empty());
    assert_eq!(story(&ran.events), "Done");
    assert_eq!(world.row().unwrap().version, written);
    assert!(!world.server_folder_exists());
}

#[test]
fn a_plan_that_would_make_or_replace_the_machine_is_refused_with_the_store_and_folder_unchanged() {
    let (world, _, _) = made(World::in_memory());
    world.set("plan-summary", REPLACE_MACHINE);
    let written = world.row().unwrap().version;

    let refused = world.engine().plan(&update()).unwrap_err();

    assert_eq!(
        refused.message,
        "the plan would make or replace the machine of orchard: server update never does; run drydock server destroy orchard, then drydock server new orchard"
    );
    assert_eq!(world.row().unwrap().version, written);
    assert_eq!(world.applies(), 1, "only the apply that made the server");
    assert!(!world.server_folder_exists());
}

#[test]
fn an_address_that_differs_alone_is_refused_with_the_store_and_folder_unchanged() {
    let (world, _, _) = made(World::in_memory());
    world.set("plan-summary", CHANGES_AN_ADDRESS);
    world.set("plan-summary-targeted", NO_CHANGE);
    let written = world.row().unwrap().version;

    let refused = world.engine().plan(&update()).unwrap_err();

    assert_eq!(
        refused.message,
        "nothing of server orchard itself differs; svc:tally, an app's address, does: run the add or the remove of the app it belongs to again"
    );
    assert_eq!(world.row().unwrap().version, written);
    assert_eq!(world.applies(), 1, "only the apply that made the server");
    assert!(!world.server_folder_exists());
}

#[test]
fn an_object_that_is_neither_the_servers_own_nor_an_address_is_refused_even_beside_a_change() {
    let (world, _, _) = made(World::in_memory());
    world.set("plan-summary", CHANGES_A_FIREWALL);
    world.set("plan-summary-targeted", ONE_CHANGE);
    let written = world.row().unwrap().version;

    let refused = world.engine().plan(&update()).unwrap_err();

    assert_eq!(
        refused.message,
        "OpenTofu's plan for orchard also changes vultr_firewall_group.server, which is neither the server's own part nor an app's address: nothing was done; server update does not know that object of the recipe, which is a bug of this drydock: report it with this message"
    );
    assert_eq!(world.row().unwrap().version, written);
    assert_eq!(world.applies(), 1, "only the apply that made the server");
    assert!(!world.server_folder_exists());
}

#[test]
fn an_update_applies_the_servers_own_part_and_says_an_address_that_differs_is_left() {
    let (world, _, _) = made(World::in_memory());
    world.set("plan-summary", CHANGES_AN_ADDRESS);
    world.set("plan-summary-targeted", ONE_CHANGE);
    // What the server's making asked of tofu is not what this test reads.
    world.set("tofu-args", "");

    let ran = world.go_with(&update(), &|| false);

    assert_eq!(
        rows(&ran.plan),
        [
            (Account::Vultr, Verb::Change),
            (Account::OnePassword, Verb::Record)
        ]
    );
    assert_eq!(
        ran.plan.steps[0].footnote.as_deref(),
        Some(
            "svc:tally, an app's address, differs too: server update leaves it; run the add or the remove of the app it belongs to again"
        )
    );
    assert_eq!(story(&ran.events), "start 0, done 0, start 1, done 1, Done");
    let args = world.recorded("tofu-args");
    let plans: Vec<&str> = args.lines().filter(|l| l.starts_with("plan ")).collect();
    let kept = plans.iter().find(|l| l.contains(" -out=")).unwrap();
    assert!(
        kept.contains("-target=vultr_instance.server -target=tailscale_tailnet_key.join"),
        "the plan kept for the apply is limited to the server's own part: {kept}"
    );
    assert!(
        plans
            .iter()
            .any(|l| !l.contains(" -out=") && !l.contains("-target=")),
        "the plan that finds the address is of the whole description"
    );
}

// The refusal comes before the folder is taken: a taken folder would be claimed and settled.
#[test]
fn an_unknown_or_a_half_made_server_is_refused_and_a_folder_left_by_a_killed_run_stays() {
    type Left = fn() -> World;
    // (what is left, what is said)
    let rows: [(&str, Left, &str); 2] = [
        (
            "unknown",
            || {
                let world = World::in_memory();
                world.leave_a_killed_new();
                world
            },
            "1Password holds no server named orchard: drydock server new orchard makes it",
        ),
        (
            "half made",
            || {
                let (world, record, lineage) = half_made(World::in_memory());
                world.leave(&state_text(0, &lineage, "older"), &record);
                world
            },
            "server orchard is not finished: run the same drydock server new orchard again, with the same flags, to finish it",
        ),
    ];
    for (case, left, said) in rows {
        let world = left();
        let before = folder_of(&world);

        let refused = world.engine().plan(&update()).unwrap_err();

        assert_eq!(refused.message, said, "{case}");
        assert_eq!(folder_of(&world), before, "{case}");
    }
}

#[test]
fn a_rerun_after_a_killed_apply_stores_what_it_left_and_then_has_nothing_to_change() {
    let (world, _, _) = made(World::in_memory());
    let left = world.leave_next_state();

    let ran = world.go_with(&update(), &|| false);

    assert_eq!(
        ran.plan.steps,
        [Step::left_behind(&[orchard_name()], false)]
    );
    assert_eq!(story(&ran.events), "start 0, done 0, Done");
    let stored = world.row().unwrap().state.unwrap();
    assert_eq!(String::from_utf8_lossy(stored.bytes()), left);
    assert!(!world.server_folder_exists());
}
