//! `storage move` as the engine plans and runs it: its rows, what the server and Vultr are asked,
//! what 1Password holds after, and what is refused before anything is changed. Stand-ins for
//! `tofu`, `ssh` and `curl`; the server's own half is tested in `drydock-server`.

mod common;
mod engine_rig;
mod support;

use std::time::Duration;

use drydock::engine::VolumeAction;
use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::{Account, Verb};
use drydock::model::{SeenVolume, VolumeFile};
use drydock_core::types::{VolumeKind, VolumeName};
use engine_rig::moving::{bigger, move_data, ready_to_move};
use engine_rig::volume::{
    VolumeRan, attach_data_to, data, destroy_data, new_data, new_named, with_orchard,
};
use engine_rig::{World, orchard_name, what_failed};

const KEPT: &str = "Kept: volume data (40 GB, performance), now free, with its data as it was at the switch. It goes on costing money until drydock storage destroy data deletes it and all data on it.";

fn go(world: &World) -> VolumeRan {
    world.volume(&move_data()).unwrap()
}

fn notes(events: &[Event]) -> Vec<&str> {
    (events.iter())
        .filter_map(|e| match e {
            Event::Note { message } => Some(message.as_str()),
            _ => None,
        })
        .collect()
}

fn lines_of(events: &[Event], at: usize) -> Vec<&str> {
    (events.iter())
        .filter_map(|e| match e {
            Event::Output { step, line } if *step == at => Some(line.as_str()),
            _ => None,
        })
        .collect()
}

fn on_orchard(record: &VolumeFile) -> bool {
    record
        .instance
        .as_ref()
        .is_some_and(|i| i.as_str() == "inst-orchard")
}

fn seen(name: VolumeName) -> Option<SeenVolume> {
    Some(SeenVolume {
        name,
        instance: "inst-orchard".to_owned().try_into().unwrap(),
    })
}

#[test]
fn a_moves_plan_has_a_row_for_each_part_and_says_before_the_yes_what_it_costs() {
    let world = ready_to_move();
    let calls = world.recorded("volume-calls");

    let plan = world.engine().plan_volume(&move_data()).unwrap();

    assert_eq!(
        plan.title,
        "Move /data of orchard from volume data to volume bigger"
    );
    let rows: Vec<_> = (plan.steps.iter())
        .map(|s| (s.account, s.verb, s.target.as_str(), s.footnote.as_deref()))
        .collect();
    assert_eq!(
        rows,
        [
            (
                Account::Server,
                Verb::Change,
                "setup: drydock's own, and whether volume bigger has room",
                None
            ),
            (
                Account::OnePassword,
                Verb::Record,
                "server: orchard (/data is volume data)",
                None
            ),
            (
                Account::Vultr,
                Verb::Change,
                "volume: bigger (attach to orchard)",
                Some("volume bigger has to be empty: one that was used before is refused")
            ),
            (Account::OnePassword, Verb::Record, "volume: bigger", None),
            (
                Account::Server,
                Verb::Change,
                "/data: from volume data to volume bigger",
                Some(
                    "the apps run on during a first copy. Then they are stopped, and stay down until the rest is copied, both volumes are compared and the new one is at /data: the more data, the longer. After that only what starts with the server runs again"
                )
            ),
            (
                Account::Vultr,
                Verb::Change,
                "volume: data (detach from orchard)",
                Some(
                    "volume data keeps its data as it is at the switch, and goes on costing money until drydock storage destroy data"
                )
            ),
            (Account::Vultr, Verb::Wait, "volume: data to be free", None),
            (Account::OnePassword, Verb::Record, "volume: data", None),
            (
                Account::OnePassword,
                Verb::Record,
                "server: orchard (/data is volume bigger)",
                None
            ),
        ]
    );
    assert_eq!(world.recorded("volume-calls"), calls, "Vultr is not asked");
    assert_eq!(world.at_data(), None);
}

#[test]
fn a_move_ends_with_the_new_volume_on_the_server_and_the_old_one_free() {
    let world = ready_to_move();
    world.set("not-back", r#"[{"app":"tally","name":"tally-db"}]"#);

    let ran = go(&world);

    assert_eq!(ran.ending, Ending::Done, "{}", what_failed(&ran.events));
    assert_eq!(
        world.recorded("move-starts"),
        "data sgp-0123456789abcd bigger sgp-bigger\n"
    );
    let (old, new) = (world.record_of(&data()), world.record_of(&bigger()));
    assert_eq!(old.instance, None);
    assert!(on_orchard(&new));
    assert_eq!(new.server, Some(orchard_name()));
    assert_eq!(world.at_data(), seen(bigger()));
    assert_eq!(
        notes(&ran.events),
        [
            "orchard ran 2 steps",
            "tally: container tally-db ran before the move and did not run again after it: nothing on orchard starts it by itself",
            KEPT
        ]
    );
}

#[test]
fn a_move_tells_where_the_server_is_and_how_far_the_copy_got() {
    let world = ready_to_move();
    world.set(
        "move-goes",
        "copying 1000000000 4000000000\ncopying 1000000000 4000000000\noffline\ncopying 3000000000 4000000000\nstopping\nmoved\n",
    );

    let ran = go(&world);

    assert_eq!(
        lines_of(&ran.events, 4),
        [
            "copies while the apps run",
            "copied 1.0 of 4.0 GB (25%)",
            "orchard does not answer: it goes on by itself, and drydock logs in again",
            "copied 3.0 of 4.0 GB (75%)",
            "stops the apps: they are down from here",
        ]
    );
    assert_eq!(ran.ending, Ending::Done);
}

#[test]
fn each_part_is_recorded_before_the_next_one_begins() {
    let world = ready_to_move();
    let engine = world.engine();
    let plan = engine.plan_volume(&move_data()).unwrap();
    let mut held = Vec::new();

    engine
        .run_volume(
            &move_data(),
            &plan,
            &mut |event| {
                if let Event::StepDone { step } = event {
                    held.push((
                        step,
                        world.at_data().map(|seen| seen.name.to_string()),
                        on_orchard(&world.record_of(&data())),
                        on_orchard(&world.record_of(&bigger())),
                    ));
                }
            },
            &|| false,
        )
        .unwrap();

    // The step that was done, the volume the server's record names, and whether the old and the
    // new one are recorded on the server.
    let at = |name: &str| Some(name.to_owned());
    assert_eq!(
        held,
        [
            (0, None, true, false),
            (1, at("data"), true, false),
            (2, at("data"), true, false),
            (3, at("data"), true, true),
            (4, at("data"), true, true),
            (5, at("data"), true, true),
            (6, at("data"), true, true),
            (7, at("data"), false, true),
            (8, at("bigger"), false, true),
        ]
    );
}

#[test]
fn an_attach_whose_plan_is_anything_else_is_refused_and_nothing_is_applied() {
    let cases = [
        ("plan-action", "replace", "would replace volume bigger"),
        ("plan-action", "delete", "would replace volume bigger"),
        ("plan-action", "create", "would make a new volume bigger"),
        ("plan-action", "no-op", "shows no change of volume bigger"),
        ("plan-changes-size", "", "does more than attach it"),
        ("plan-attaches-to", "inst-grove", "does more than attach it"),
        (
            "attached-since-refresh",
            "inst-grove",
            "does more than attach it",
        ),
    ];
    for (knob, text, said) in cases {
        let world = ready_to_move();
        world.set(knob, text);
        let applies = world.volume_applies();

        let ran = go(&world);

        assert_eq!(ran.ending, Ending::Failed, "{knob} {text}");
        let failed = what_failed(&ran.events);
        assert!(failed.contains(said), "{knob} {text}: {failed}");
        assert_eq!(world.volume_applies(), applies, "{knob} {text}");
        assert_eq!(world.recorded("move-starts"), "", "{knob} {text}");
    }
}

#[test]
fn the_detach_is_one_live_call_for_the_old_volume_and_shows_no_key() {
    let world = ready_to_move();
    let applies = world.volume_applies();

    go(&world);

    assert_eq!(
        world.recorded("detaches"),
        "--disable --silent --show-error --fail --max-time 20 --header @- --header Content-Type: application/json --data {\"live\":true} https://api.vultr.com/v2/blocks/vol-1/detach\n"
    );
    assert_eq!(
        world.volume_applies() - applies,
        1,
        "OpenTofu applied the attach alone"
    );
}

#[test]
fn the_old_volume_is_detached_only_when_the_server_and_vultr_say_so() {
    let cases = [
        (
            "the server still uses it",
            ("old-in-use", ""),
            4,
            "the data is on volume bigger, but orchard still uses volume data: run the same command again",
        ),
        (
            "Vultr shows it on another machine",
            ("at-vultr.vol-1", "inst-grove"),
            5,
            "Vultr shows volume data on instance inst-grove, not on the machine of orchard: nothing was detached",
        ),
    ];
    for (case, (knob, text), step, said) in cases {
        let world = ready_to_move();
        world.set(knob, text);
        let mut engine = world.engine();
        engine.update_window = Duration::ZERO;
        let plan = engine.plan_volume(&move_data()).unwrap();
        let mut events = Vec::new();

        let ending = engine
            .run_volume(&move_data(), &plan, &mut |e| events.push(e), &|| false)
            .unwrap();

        assert_eq!(ending, Ending::Failed, "{case}");
        assert!(
            events.contains(&Event::StepFailed {
                step,
                message: said.to_owned()
            }),
            "{case}: {}",
            what_failed(&events)
        );
        assert_eq!(world.recorded("detaches"), "", "{case}");
        assert!(on_orchard(&world.record_of(&data())), "{case}");
    }
}

#[test]
fn a_volume_vultr_still_shows_attached_after_the_detach_stays_recorded_so() {
    let world = ready_to_move();
    world.set("detach-does-nothing", "");

    let ran = go(&world);

    assert_eq!(ran.ending, Ending::Failed);
    assert_eq!(
        what_failed(&ran.events),
        "Vultr still shows volume data attached after 12 tries: it stays recorded as attached, and the next flow reads Vultr again"
    );
    assert_eq!(
        notes(&ran.events),
        [
            "orchard ran 2 steps",
            "the data is on volume bigger and the apps run on it, but the move has not ended: run the same command again to take volume data off orchard and record it"
        ]
    );
    assert!(on_orchard(&world.record_of(&data())));
    assert_eq!(world.at_data(), seen(data()));
}

#[test]
fn a_volume_that_cannot_take_the_data_is_refused_before_it_is_attached() {
    let named = |name: &str| VolumeName::try_from(name.to_owned()).unwrap();
    let to = |name: &str| VolumeAction::Move {
        name: data(),
        to: named(name),
    };
    let ready = |world: &World| {
        world.volume(&new_data(40)).unwrap();
        world.volume(&attach_data_to("orchard")).unwrap();
        world
            .volume(&new_named(bigger(), 80, VolumeKind::Performance))
            .unwrap();
    };
    let elsewhere = |world: &World| {
        ready(world);
        let mut row = world.item_of(&bigger()).unwrap();
        row.record.region = "ewr".to_owned().try_into().unwrap();
        world
            .store()
            .write_volume(drydock::store::VolumeWrite {
                volume: bigger(),
                record: row.record,
                state: None,
            })
            .unwrap();
    };
    // Freed by the destroy of its server, which leaves its data on it.
    let used = |world: &World| {
        ready(world);
        let mut row = world.item_of(&bigger()).unwrap();
        row.record.server = Some("grove".to_owned().try_into().unwrap());
        world
            .store()
            .write_volume(drydock::store::VolumeWrite {
                volume: bigger(),
                record: row.record,
                state: None,
            })
            .unwrap();
    };
    // Taken off in Vultr's console since, which 1Password was not told.
    let on_another = |world: &World| {
        ready(world);
        let mut row = world.item_of(&bigger()).unwrap();
        row.record.server = Some("grove".to_owned().try_into().unwrap());
        row.record.instance = Some("inst-grove".to_owned().try_into().unwrap());
        world
            .store()
            .write_volume(drydock::store::VolumeWrite {
                volume: bigger(),
                record: row.record,
                state: None,
            })
            .unwrap();
    };
    let old_free = |world: &World| {
        world.volume(&new_data(40)).unwrap();
        world
            .volume(&new_named(bigger(), 80, VolumeKind::Performance))
            .unwrap();
    };
    type Setup<'a> = &'a dyn Fn(&World);
    let cases: [(&str, Setup, VolumeAction, &str); 7] = [
        (
            "of another region",
            &elsewhere,
            to("bigger"),
            "volume bigger is in ewr and orchard in sgp: a volume attaches only to a server of its own region",
        ),
        (
            "used before",
            &used,
            to("bigger"),
            "volume bigger was on grove before and is not empty: a move needs a new volume, from drydock storage new",
        ),
        (
            "recorded on another server",
            &on_another,
            to("bigger"),
            "1Password has volume bigger on grove, not free: a move needs a new volume that was on no server, from drydock storage new",
        ),
        (
            "unknown",
            &ready,
            to("logs"),
            "1Password holds no volume named logs",
        ),
        (
            "the same one",
            &ready,
            to("data"),
            "a move needs two volumes, not the same twice",
        ),
        (
            "from a volume on no server",
            &old_free,
            to("bigger"),
            "volume data is on no server: there is no /data to move from it",
        ),
        (
            "the other way round",
            &ready,
            VolumeAction::Move {
                name: bigger(),
                to: data(),
            },
            "volume bigger is on no server, and volume data is on orchard: nothing is left to move",
        ),
    ];
    for (case, setup, action, said) in cases {
        let world = with_orchard();
        setup(&world);
        let applies = world.volume_applies();

        let refused = world.engine().plan_volume(&action).unwrap_err();

        assert_eq!(refused.message, said, "{case}");
        assert_eq!(world.volume_applies(), applies, "{case}");
    }
}

#[test]
fn a_volume_with_too_little_room_or_with_moved_data_on_it_is_refused_after_the_first_row() {
    let cases = [
        (
            "too small",
            ("data-needs", "80000000001"),
            "what /data of orchard holds needs a volume of 81 GB or more, and volume bigger has 80 GB: nothing was changed at Vultr; grow it with drydock storage grow bigger, or make a larger one with drydock storage new",
        ),
        (
            "the old one of an earlier move",
            ("move-was", "bigger sgp-bigger data sgp-0123456789abcd"),
            "volume bigger still has the data that was moved from it to volume data: a move needs a new volume, from drydock storage new",
        ),
    ];
    for (case, (knob, text), said) in cases {
        let world = ready_to_move();
        world.set("move-now", "moved\n");
        world.set(knob, text);
        let applies = world.volume_applies();

        let ran = go(&world);

        assert_eq!(ran.ending, Ending::Failed, "{case}");
        assert_eq!(what_failed(&ran.events), said, "{case}");
        assert_eq!(world.volume_applies(), applies, "{case}");
        assert_eq!(world.record_of(&bigger()).instance, None, "{case}");
        assert_eq!(world.at_data(), None, "{case}");
    }
}

#[test]
fn a_new_volume_that_vultr_shows_on_another_machine_is_not_taken_from_it() {
    let world = ready_to_move();
    world.set("at-vultr.vol-bigger", "inst-grove");
    let applies = world.volume_applies();

    let ran = go(&world);

    assert_eq!(
        what_failed(&ran.events),
        "volume bigger is attached to instance inst-grove: it is freed when that server is destroyed"
    );
    assert_eq!(world.volume_applies(), applies);
    assert_eq!(world.recorded("move-starts"), "");
}

const WAY_OUT: &str = "The apps run on volume data as before, and nothing on it was changed. Volume bigger is still attached to orchard, and no move can use it. To get rid of it: take it off orchard in Vultr's console (drydock has not seen whether that restarts the server), then run drydock storage destroy bigger, and make another one with drydock storage new";

#[test]
fn a_new_volume_the_server_refuses_is_told_with_the_way_out_and_can_be_destroyed_after_it() {
    let not_empty =
        "storage: volume bigger is not empty: a move needs a new volume, from storage new";
    let too_small = "storage: /data holds 61 GB and volume bigger has room for 60 GB: it needs a volume of 67 GB or more";
    let goes_and_fails = format!("preparing\nfailed 0 0 {too_small}\n");
    let unfit = "storage: volume bigger cannot be used for a move: the disk has the signature xfs: drydock formats only a disk that shows no data at all and mounts only ext4";
    let cases = [
        (
            ("move-refused", unfit),
            format!("the server did not start the move (status 1): {unfit}\n{WAY_OUT}"),
        ),
        (
            ("move-refused", not_empty),
            format!("the server did not start the move (status 1): {not_empty}\n{WAY_OUT}"),
        ),
        (
            ("move-goes", goes_and_fails.as_str()),
            format!("{too_small}\n{WAY_OUT}"),
        ),
    ];
    for ((knob, text), said) in cases {
        let world = ready_to_move();
        world.set(knob, text);

        let ran = go(&world);

        assert_eq!(what_failed(&ran.events), said, "{knob}");
        assert_eq!(world.recorded("detaches"), "", "{knob}");
        assert_eq!(world.at_data(), seen(data()), "{knob}");

        // The person takes it off in the console.
        world.set("at-vultr.vol-bigger", "");
        let destroyed = world
            .volume(&VolumeAction::Destroy { name: bigger() })
            .unwrap();

        assert_eq!(
            destroyed.ending,
            Ending::Done,
            "{knob}: {}",
            what_failed(&destroyed.events)
        );
        assert!(world.item_of(&bigger()).is_none(), "{knob}");
    }
}

#[test]
fn a_move_that_gave_up_for_another_reason_goes_on_with_the_same_command() {
    let world = ready_to_move();
    let why = "storage: /data is still in use with the apps stopped: postgres";
    world.set("move-goes", &format!("stopping\nfailed 0 0 {why}\n"));

    let ran = go(&world);
    world.unset("move-goes");
    let rerun = go(&world);

    assert_eq!(
        what_failed(&ran.events),
        format!(
            "{why}\nThe apps run on volume data as before: put that right, then run the same command again"
        )
    );
    assert_eq!(rerun.ending, Ending::Done, "{}", what_failed(&rerun.events));
    assert_eq!(world.recorded("move-starts").lines().count(), 2);
    assert_eq!(world.at_data(), seen(bigger()));
}

#[test]
fn a_move_that_gave_up_and_could_not_start_an_app_says_so_and_how_to_start_it() {
    let world = ready_to_move();
    let why = "storage: a mount failed: busy; the user manager did not start of app-tally";
    world.set("move-goes", &format!("stopping\nfailed 0 0 {why}\n"));

    let ran = go(&world);

    assert_eq!(
        what_failed(&ran.events),
        format!(
            "{why}\nThe data is on volume data as before, but not every app runs again. To start them: drydock server restart orchard. Then run the same command again"
        )
    );
}

const BY_HAND: &str = "tally: container tally-db ran before the move and did not run again after it: nothing on orchard starts it by itself";

#[test]
fn a_move_that_gave_up_names_the_containers_it_left_down_also_when_the_next_try_is_refused() {
    let world = ready_to_move();
    world.set("not-back", r#"[{"app":"tally","name":"tally-db"}]"#);
    world.set("move-goes", "stopping\nfailed 0 0 storage: in use\n");

    let gave_up = go(&world);
    world.set("move-refused", "storage: this server has no rsync");
    let refused = go(&world);

    for ran in [gave_up, refused] {
        assert_eq!(ran.ending, Ending::Failed);
        assert!(notes(&ran.events).contains(&BY_HAND), "{:?}", ran.events);
    }
}

#[test]
fn a_run_with_only_the_last_record_left_names_the_containers_that_did_not_come_back() {
    let world = ready_to_move();
    world.set("not-back", r#"[{"app":"tally","name":"tally-db"}]"#);
    let engine = world.engine();
    let plan = engine.plan_volume(&move_data()).unwrap();
    let heard = std::cell::Cell::new(false);
    let stopped = engine
        .run_volume(
            &move_data(),
            &plan,
            &mut |event| heard.set(heard.get() || event == Event::StepStarted { step: 7 }),
            &|| heard.get(),
        )
        .unwrap();
    assert_eq!(stopped, Ending::Stopped);

    let rerun = go(&world);

    assert_eq!(rerun.ending, Ending::Done);
    assert_eq!(notes(&rerun.events), [BY_HAND, KEPT]);
}

#[test]
fn the_old_volume_is_refused_as_a_new_one_after_the_move_and_is_destroyed_when_asked() {
    let world = ready_to_move();
    go(&world);

    let again = world.engine().plan_volume(&move_data()).unwrap_err();
    let back = world
        .engine()
        .plan_volume(&VolumeAction::Move {
            name: bigger(),
            to: data(),
        })
        .unwrap_err();
    let destroyed = world.volume(&destroy_data()).unwrap();

    assert_eq!(
        again.message,
        "volume data is on no server, and volume bigger is on orchard: nothing is left to move"
    );
    assert_eq!(
        back.message,
        "volume data was on orchard before and is not empty: a move needs a new volume, from drydock storage new"
    );
    assert_eq!(destroyed.ending, Ending::Done);
    assert!(world.item_of(&data()).is_none());
}
