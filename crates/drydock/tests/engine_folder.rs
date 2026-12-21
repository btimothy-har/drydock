//! What the engine does with what a killed run left in the server's folder, before it touches
//! anything: a state or record it cannot settle it refuses by name, an item whose state does not
//! match its marks it says so, and an OpenTofu still at work it never goes near.

mod common;
mod engine_rig;
mod support;

use std::fs;

use drydock::engine::plan::Plan;
use engine_rig::{EDIT_MARKS, World, made, orchard, state_text};

#[test]
fn a_state_in_the_folder_that_cannot_be_told_from_the_stores_is_refused_by_name_and_left_as_it_is()
{
    type Left = fn(&str) -> String;
    let rows: [(&str, Left); 3] = [
        ("a state of another lineage", |_| {
            state_text(9, "other", "opaque")
        }),
        ("a file that is not a state", |_| "not a state".to_owned()),
        ("the same serial with other bytes", |lineage| {
            state_text(1, lineage, "other")
        }),
    ];

    for (case, left) in rows {
        let (world, record, lineage) = made(World::in_memory());
        let text = left(&lineage);
        let path = world.leave(&text, &record);
        let folder = world.server_folder().display().to_string();
        let applied = world.applies();
        let nothing = Plan {
            title: String::new(),
            steps: Vec::new(),
        };

        let planned = world.engine().plan(&orchard()).unwrap_err();
        let ran = world
            .engine()
            .run(&orchard(), &nothing, &mut |_| (), &|| false)
            .unwrap_err();

        assert!(
            planned.message.contains(&folder),
            "{case}: {}",
            planned.message
        );
        assert!(ran.message.contains(&folder), "{case}: {}", ran.message);
        assert_eq!(fs::read_to_string(path).unwrap(), text, "{case}");
        assert_eq!(world.applies(), applied, "{case}");
        assert_eq!(world.row().unwrap().state_serial, 1, "{case}");
    }
}

#[test]
fn an_opentofu_still_at_work_refuses_the_plan_before_the_folder_is_touched() {
    let (world, record, lineage) = made(World::in_memory());
    // A stale state, which a plan would replace by the store's own, if it got that far.
    let stale = state_text(0, &lineage, "stale");
    let path = world.leave(&stale, &record);
    let running = fs::File::create(world.server_folder().join("terraform.tfout")).unwrap();
    running.lock().unwrap();

    let refused = world.engine().plan(&orchard()).unwrap_err();

    assert!(
        refused.message.contains("still going on"),
        "{}",
        refused.message
    );
    assert_eq!(fs::read_to_string(path).unwrap(), stale);
}

#[test]
fn a_plan_says_in_its_first_row_that_the_state_in_1password_did_not_match_its_marks() {
    let (world, record, lineage) = made(World::over_vault());
    world.by_hand(&EDIT_MARKS);
    world.leave(&state_text(9, &lineage, "left"), &record);

    let plan = world.engine().plan(&orchard()).unwrap();

    assert_eq!(
        plan.steps[0].target,
        "server orchard, left by an earlier run (the state 1Password holds for it does not match its own marks; the one left replaces it)"
    );
}

#[test]
fn a_state_in_1password_that_does_not_match_its_marks_is_refused_by_name_without_a_folder_to_replace_it()
 {
    let (world, _, _) = made(World::over_vault());
    world.by_hand(&EDIT_MARKS);

    let refused = world.engine().plan(&orchard()).unwrap_err();

    assert!(
        refused.message.contains("1Password's item for orchard"),
        "{}",
        refused.message
    );
}

#[test]
fn a_record_in_the_folder_that_cannot_be_read_is_refused_by_name_and_the_folder_stays() {
    let (world, record, lineage) = made(World::in_memory());
    let left = state_text(2, &lineage, "left");
    let state = world.leave(&left, &record);
    fs::write(
        world.server_folder().join("record.json"),
        r#"{"region":"sg"#,
    )
    .unwrap();
    let folder = world.server_folder().display().to_string();

    let refused = world.engine().plan(&orchard()).unwrap_err();

    assert!(refused.message.contains(&folder), "{}", refused.message);
    assert!(
        refused.message.contains("move the folder aside"),
        "{}",
        refused.message
    );
    assert_eq!(fs::read_to_string(state).unwrap(), left);
}
