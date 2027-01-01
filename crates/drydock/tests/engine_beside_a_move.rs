//! The other actions on a server that has two volumes since a move of its `/data`: refused with
//! the command that finishes the move while there is one to finish, and at work on the old volume,
//! as if the new one were not there, after a move that gave up.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use app_rig::switching::{PRIVATE, switch};
use app_rig::{Apps, app, held_app, remove_tally, tally};
use drydock::engine::event::{Ending, Event};
use drydock::engine::{Action, VolumeAction};
use drydock::model::ServerFile;
use engine_rig::destroy::destroy_orchard;
use engine_rig::moving::{bigger, in_a_move};
use engine_rig::volume::{data, grow_data, with_orchard};
use engine_rig::{World, orchard_name, story, what_failed};
use serde_json::{Value, json};

const UNFINISHED: [&str; 3] = ["copying 1 4\n", "starting\n", "moved\n"];
const GAVE_UP: &str = "failed 0 0 storage: volume bigger is not empty\n";

fn finish(old: &str) -> String {
    format!(
        "the move of /data from volume {old} to bigger has not ended: drydock storage move {old} bigger finishes it"
    )
}

fn holds_tally(record: &mut ServerFile) {
    record
        .apps
        .insert(app("tally"), held_app(18080, Some("tally"), true));
}

fn no_app(_: &mut ServerFile) {}

type Case = (&'static str, fn(&mut ServerFile), Action);

fn on_the_server() -> [Case; 6] {
    let name = orchard_name();
    [
        ("app add", no_app, tally()),
        ("app address", holds_tally, switch("tally", PRIVATE)),
        ("app remove", holds_tally, remove_tally(false)),
        ("app remove --purge", holds_tally, remove_tally(true)),
        (
            "server update",
            no_app,
            Action::Update { name: name.clone() },
        ),
        ("server restart", no_app, Action::Restart { name }),
    ]
}

#[test]
fn a_server_action_beside_an_unfinished_move_is_refused_with_the_command_that_finishes_it() {
    for (case, held, action) in on_the_server() {
        for stage in UNFINISHED {
            let apps = Apps::beside_a_move(stage, held);

            let refused = apps.engine().plan(&action).unwrap_err();

            assert_eq!(refused.message, finish("pgdata"), "{case}, {stage}");
        }
    }
}

#[test]
fn a_server_action_after_a_move_that_gave_up_works_on_the_old_volume() {
    let pgdata = json!({"volume": "pgdata", "serial": "sgp-0123456789abcd"});
    for (case, held, action) in on_the_server() {
        let apps = Apps::beside_a_move(GAVE_UP, held);
        if case.starts_with("app remove") {
            apps.world.set("user", "active\n");
        }
        // The server lacks this program's setup, so an update has something to apply.
        if case == "server update" {
            apps.server_says(
                r#"{"version":1,"steps":[{"step":"timer","did":"changed"}],"notes":[],"failed":null}"#,
            );
        }
        apps.world.set("after-reboot", "new\n");
        let mut engine = apps.engine();
        engine.join_window = std::time::Duration::from_secs(60);
        let plan = engine
            .plan(&action)
            .unwrap_or_else(|e| panic!("{case}: {}", e.message));
        let mut events = Vec::new();

        let ending = engine
            .run(&action, &plan, &mut |e| events.push(e), &|| false)
            .unwrap();

        assert_eq!(ending, Ending::Done, "{case}: {}", what_failed(&events));
        if case != "server restart" {
            let sent: Value = serde_json::from_str(&apps.sent("apply")).unwrap();
            assert_eq!(sent["storage"], pgdata, "{case}");
        }
    }
}

#[test]
fn a_grow_or_a_destroy_beside_an_unfinished_move_is_refused_and_changes_nothing() {
    for stage in UNFINISHED {
        let world = in_a_move(with_orchard(), stage).ready_to_destroy();
        let applies = world.volume_applies();
        let grow_bigger = VolumeAction::Grow {
            name: bigger(),
            size_gb: 200,
        };

        let said = [
            world.engine().plan_volume(&grow_data(80)).unwrap_err(),
            world.engine().plan_volume(&grow_bigger).unwrap_err(),
            world.engine().plan(&destroy_orchard()).unwrap_err(),
        ];

        for refused in said {
            assert_eq!(refused.message, finish("data"), "{stage}");
        }
        assert_eq!(world.volume_applies(), applies, "{stage}");
    }
}

#[test]
fn a_grow_after_a_move_that_gave_up_grows_the_old_volume_on_the_server() {
    let world = in_a_move(with_orchard(), "copying 1 4\n");
    world.set("move-now", GAVE_UP);
    world.set("server-requests", "");

    let ran = world.volume(&grow_data(80)).unwrap();

    assert_eq!(ran.ending, Ending::Done, "{}", what_failed(&ran.events));
    assert_eq!(world.record_of(&data()).size_gb, 80);
    let sent: Value = serde_json::from_str(world.recorded("server-requests").trim()).unwrap();
    assert_eq!(sent["storage"]["volume"], "data");
}

fn destroyed_after_it_gave_up(purge: bool) -> (World, Vec<Event>) {
    let world = in_a_move(with_orchard(), "copying 1 4\n").ready_to_destroy();
    world.set("move-now", GAVE_UP);
    // The machine takes both volumes' attachments with it.
    world.set("attached-at-vultr", "");
    let action = Action::Destroy {
        name: orchard_name(),
        purge,
    };
    let engine = world.engine();
    let plan = engine.plan(&action).unwrap();
    let mut events = Vec::new();
    let ending = engine
        .run(&action, &plan, &mut |e| events.push(e), &|| false)
        .unwrap();
    assert_eq!(ending, Ending::Done, "{}", story(&events));
    (world, events)
}

#[test]
fn a_destroy_after_a_move_that_gave_up_frees_the_old_volume_and_names_the_new_one() {
    for purge in [false, true] {
        let (world, events) = destroyed_after_it_gave_up(purge);

        let old = world.item_of(&data());
        assert_eq!(old.is_none(), purge, "a purge deletes the volume at /data");
        assert!(old.is_none_or(|row| row.record.instance.is_none()));
        assert!(
            events.contains(&Event::Note {
                message: "volume bigger was on the same machine: drydock storage destroy bigger deletes it and all data on it".to_owned()
            }),
            "purge {purge}: {}",
            story(&events)
        );
        // The stand-in for Vultr lost every volume with the one that was purged.
        if purge {
            world.unset("vultr-lost-it");
        }
        let bigger = VolumeAction::Destroy { name: bigger() };
        let gone = world.volume(&bigger).unwrap();
        assert_eq!(gone.ending, Ending::Done, "{}", what_failed(&gone.events));
    }
}

#[test]
fn a_destroy_of_a_server_that_does_not_answer_names_the_volume_to_take_off_and_then_works() {
    let world = in_a_move(with_orchard(), "copying 1 4\n").ready_to_destroy();
    world.set("server-offline", "");

    let refused = world.engine().plan(&destroy_orchard()).unwrap_err().message;

    assert_eq!(
        refused,
        "volumes data and bigger are both on the machine of orchard, and drydock could not ask it whether a move from data to bigger has ended: No response from orchard. Check it is online, then run again\nRun this again when it answers. If it no longer does: take volume bigger off in Vultr's console, then run drydock storage grow bigger 80, its present size, which only reads Vultr again, and then this again. Both volumes keep their data: look at both before you destroy one"
    );

    world.set("at-vultr.vol-bigger", "");
    let read_again = VolumeAction::Grow {
        name: bigger(),
        size_gb: 80,
    };
    let read = world.volume(&read_again).unwrap();
    assert_eq!(read.ending, Ending::Done, "{}", what_failed(&read.events));
    assert_eq!(world.record_of(&bigger()).instance, None);
    world.set("attached-at-vultr", "");
    let destroy = destroy_orchard();
    let engine = world.engine();
    let plan = engine.plan(&destroy).unwrap();
    let ending = engine.run(&destroy, &plan, &mut |_| (), &|| false).unwrap();
    assert_eq!(ending, Ending::Done);
    assert_eq!(world.record_of(&data()).instance, None);
}

#[test]
fn a_grow_that_cannot_ask_the_server_of_a_move_changes_nothing_and_says_what_to_do() {
    let world = in_a_move(with_orchard(), "copying 1 4\n");
    world.set("server-offline", "");
    let applies = world.volume_applies();

    let refused = world.engine().plan_volume(&grow_data(80)).unwrap_err();

    assert_eq!(
        refused.message,
        "1Password has volumes data and bigger both on orchard, and drydock could not ask it whether a move between them has ended: No response from orchard. Check it is online, then run again\nIf one of them was taken off in Vultr's console, run drydock storage grow with its name and its present size first, which only reads Vultr again"
    );
    assert_eq!(world.volume_applies(), applies);
}
