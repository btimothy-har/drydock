//! `server new` as the engine does it: the order of its steps, what it stores, and what stops
//! it or fails it. Stand-ins for `tofu`, `ssh` and `curl`; no account is read, no machine made.

mod common;
mod engine_rig;
mod support;

use std::cell::Cell;
use std::fs;
use std::os::unix::fs::PermissionsExt;

use drydock::engine::Action;
use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::Verb;
use drydock_core::types::{Package, Profile};
use engine_rig::{
    NEW_DONE as DONE, REPLACE_MACHINE, World, half_made, orchard, orchard_in, orchard_name,
    state_text, story, what_failed,
};

const LOGIN_NOTE: &str = "to log in, run ssh admin@orchard";
const REFUSED: &str = "server orchard already exists: bring it up to date with drydock server update orchard, change its toolchain with drydock toolchain orchard, or run drydock server destroy orchard to start over";

#[test]
fn a_run_does_the_steps_in_order_and_ends_by_telling_how_to_log_in() {
    let world = World::in_memory();

    let ran = world.go(&|| false);

    assert_eq!(ran.events[0], Event::Preparing);
    assert_eq!(story(&ran.events), DONE);
    assert!(
        matches!(
            &ran.events[ran.events.len() - 2..],
            [Event::Note { message }, Event::Finished { ending: Ending::Done }] if message == LOGIN_NOTE
        ),
        "{:?}",
        ran.events
    );
}

#[test]
fn a_run_stores_the_state_and_the_host_key_it_learned_and_leaves_no_server_folder() {
    let world = World::in_memory();

    world.go(&|| false);

    let row = world.row().unwrap();
    assert_eq!(row.state_serial, 1, "the state OpenTofu wrote");
    assert_eq!(
        world.host_key().as_deref(),
        Some("ssh-ed25519 AAAAC3first"),
        "the key ssh showed"
    );
    assert!(
        world
            .recorded("ssh-calls")
            .contains("admin@orchard.example-tailnet.ts.net true")
    );
    assert!(!world.server_folder_exists());
}

#[test]
fn a_run_over_a_half_made_server_logs_in_trusting_the_recorded_host_key_only() {
    let world = World::in_memory();
    world.go_half_way();

    let ran = world.go(&|| false);

    assert_eq!(ran.plan.steps[1].target, "admin login (host key known)");
    assert_eq!(ran.ending, Ending::Done);
    assert_eq!(
        world.recorded("known-hosts-seen"),
        "orchard.example-tailnet.ts.net ssh-ed25519 AAAAC3first\n"
    );
}

#[test]
fn a_server_new_over_a_made_server_is_refused_before_anything_is_done() {
    let with_lists = Action::New {
        name: orchard_name(),
        region: None,
        size: None,
        storage: None,
        profiles: Some(vec![Profile::Desk]),
        packages: Some(vec![Package::try_from("jq".to_owned()).unwrap()]),
    };
    // (what the second `server new` is given)
    let rows = [
        ("no flags", orchard()),
        ("toolchain lists", with_lists),
        ("a region", orchard_in(Some("sgp"), None)),
    ];
    for (case, action) in rows {
        let world = World::in_memory();
        world.records_curl();
        world.go(&|| false);
        let calls = || {
            ["tofu-args", "ssh-calls", "install-calls", "curl-args"]
                .map(|file| world.recorded(file))
        };
        let (written, called) = (world.row().unwrap().version, calls());

        let refused = world.engine().plan(&action).unwrap_err();

        assert_eq!(refused.message, REFUSED, "{case}");
        assert_eq!(calls(), called, "{case}: no call was made");
        assert_eq!(world.row().unwrap().version, written, "{case}: no write");
        assert!(!world.server_folder_exists(), "{case}");
    }
}

// The state left is older than the row's: a settle that ran before the refusal would put the
// row's state over it, and a claim would write the vault mark beside it.
#[test]
fn the_refusal_of_a_made_server_leaves_a_folder_another_command_left_as_it_is() {
    let world = World::in_memory();
    world.go(&|| false);
    let row = world.row().unwrap();
    world.leave(
        &state_text(row.state_serial - 1, &row.state_lineage, "older"),
        &row.record,
    );
    let folder = world.server_folder();
    let held = || {
        let mut files: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| {
                let path = entry.unwrap().path();
                let text = std::fs::read_to_string(&path).unwrap();
                (path.file_name().unwrap().to_owned(), text)
            })
            .collect();
        files.sort();
        files
    };
    let before = held();

    let refused = world.engine().plan(&orchard()).unwrap_err();

    assert_eq!(refused.message, REFUSED);
    assert_eq!(held(), before);
}

// A first run that stopped, failed or was killed leaves the server marked as being made, and the
// same command finishes it; only then is it made.
#[test]
fn a_first_run_that_did_not_end_is_finished_by_the_same_command_and_the_server_is_then_made() {
    type First = fn(&World);
    // (how the first run ended)
    let rows: [(&str, First); 7] = [
        ("stopped after the apply", |w| {
            w.go_asking_during(0);
        }),
        ("stopped after the login", |w| {
            w.go_asking_during(2);
        }),
        ("stopped after the install", |w| {
            w.go_half_way();
        }),
        ("failed at the install", |w| {
            w.set("build-fails", "error: out of memory\n");
            w.go(&|| false);
            w.unset("build-fails");
        }),
        ("failed at the toolchain", |w| {
            w.set("toolchain-fails", "error: builder failed\n");
            w.go(&|| false);
            w.unset("toolchain-fails");
        }),
        ("killed after the apply", |w| {
            w.leave_next_state();
        }),
        // The switch is done, and the run was killed before it ended the making.
        ("killed after the switch", |w| {
            w.go_half_way();
            w.set("marker", "a switch\n");
        }),
    ];
    for (case, first) in rows {
        let world = World::in_memory();
        first(&world);

        let rerun = world.go(&|| false);

        assert_eq!(rerun.ending, Ending::Done, "{case}");
        assert!(!world.row().unwrap().record.making, "{case}");
        let refused = world.engine().plan(&orchard()).unwrap_err();
        assert_eq!(refused.message, REFUSED, "{case}");
    }
}

#[test]
fn a_run_whose_last_write_the_store_refuses_fails_its_record_and_leaves_the_server_unfinished() {
    let (world, _, _) = half_made(World::in_memory());
    let world = world.refusing_writes("1Password said no");

    let ran = world.go(&|| false);

    assert_eq!(
        story(&ran.events),
        "start 0, done 0, start 1, done 1, start 2, done 2, start 3, done 3, start 4, failed 4, Failed"
    );
    assert!(what_failed(&ran.events).contains("1Password said no"));
    assert!(world.row().unwrap().record.making);
    world.mend();
    assert_eq!(world.go(&|| false).ending, Ending::Done);
    assert!(!world.row().unwrap().record.making);
}

// The rerun the failure asks for must be allowed: the mark that lets it in is cleared only once the
// folder has ended.
#[test]
fn a_run_whose_folder_cannot_end_fails_its_record_and_leaves_the_mark_for_the_rerun() {
    let (world, _, _) = half_made(World::in_memory());
    let folder = world.server_folder();
    let asked = Cell::new(0);
    // The rerun has four steps before its record, each asking at its top.
    const LAST_ASK: i32 = 4;
    let lock_the_folder = || {
        asked.set(asked.get() + 1);
        if asked.get() == LAST_ASK {
            fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
        }
        false
    };

    let ran = world.go_with(&orchard(), &lock_the_folder);

    assert_eq!(ran.ending, Ending::Failed);
    assert!(what_failed(&ran.events).contains("cannot remove"));
    assert!(world.row().unwrap().record.making);
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(world.go(&|| false).ending, Ending::Done);
    assert!(!world.row().unwrap().record.making);
}

#[test]
fn a_server_that_shows_another_host_key_than_the_recorded_one_fails_the_login() {
    let world = World::in_memory();
    world.go_half_way();
    world.set("shows", "AAAAC3other");

    let ran = world.go(&|| false);

    assert_eq!(ran.ending, Ending::Failed);
    assert_eq!(
        story(&ran.events),
        "start 0, done 0, start 1, failed 1, start 4, done 4, Failed"
    );
    assert!(
        what_failed(&ran.events).contains("shows another host key than the one on record"),
        "{}",
        what_failed(&ran.events)
    );
}

// A rerun may make again a machine no login ever reached (a creation cut after the apply), and
// never one that answered a login: its host key is on record.
#[test]
fn a_rerun_whose_plan_replaces_a_machine_that_answered_a_login_is_refused() {
    let (world, _, _) = half_made(World::in_memory());
    world.set("plan-summary", REPLACE_MACHINE);

    let refused = world.engine().plan(&orchard()).unwrap_err();

    assert_eq!(
        refused.message,
        "the plan would replace the machine of orchard, which already answered a login: a server new never replaces one; run drydock server destroy orchard, then drydock server new orchard"
    );
    assert_eq!(world.applies(), 1);
}

#[test]
fn a_rerun_whose_plan_replaces_a_machine_no_login_reached_makes_it_again_and_finishes() {
    let world = World::in_memory();
    world.go_asking_during(0);
    world.set("plan-summary", REPLACE_MACHINE);
    // The machine of the cut creation never joined the tailnet.
    world.unset("applied");

    let ran = world.go(&|| false);

    assert_eq!(ran.plan.steps[0].verb, Verb::Replace);
    assert_eq!(ran.ending, Ending::Done);
    assert_eq!(world.applies(), 2);
    assert_eq!(world.host_key().as_deref(), Some("ssh-ed25519 AAAAC3first"));
}

// A wait that finds several machines of the name records none, and keeps what the record holds.
#[test]
fn the_wait_records_the_one_machine_it_finds_and_none_when_the_name_is_listed_twice() {
    const TWO: &str = r#"{"devices":[{"nodeId":"n1","hostname":"orchard","tags":["tag:drydock-server"]},{"nodeId":"n2","hostname":"orchard","tags":["tag:drydock-server"]}]}"#;
    const REJOINED: &str =
        r#"{"devices":[{"nodeId":"n3","hostname":"orchard","tags":["tag:drydock-server"]}]}"#;
    // (what Tailscale lists at the wait of each run in turn, the id the record holds after them)
    type Lists<'a> = &'a [Option<&'a str>];
    let rows: [(&str, Lists, Option<&str>); 4] = [
        ("one machine", &[None], Some("n1")),
        ("two machines of the name", &[Some(TWO)], None),
        (
            "two, over a record that holds one",
            &[None, Some(TWO)],
            Some("n1"),
        ),
        (
            "one, under a new id, over a record that holds another",
            &[None, Some(REJOINED)],
            Some("n3"),
        ),
    ];
    for (case, lists, recorded) in rows {
        let world = World::in_memory();
        let (last, earlier) = lists.split_last().unwrap();
        let set = |devices: &Option<&str>| {
            if let Some(devices) = devices {
                world.set("curl-out.devices", devices);
            }
        };
        for devices in earlier {
            set(devices);
            world.go_half_way();
        }
        set(last);

        let ran = world.go(&|| false);

        assert_eq!(ran.ending, Ending::Done, "{case}");
        let device = world.row().unwrap().record.device_id;
        assert_eq!(device.as_ref().map(|d| d.as_str()), recorded, "{case}");
    }
}

// The machine the wait found is another server's as far as drydock knows until a login has shown
// otherwise: its id is not recorded when the login fails.
#[test]
fn the_id_of_a_machine_whose_login_fails_is_not_recorded() {
    const OTHER_MACHINE: &str =
        r#"{"devices":[{"nodeId":"n9","hostname":"orchard","tags":["tag:drydock-server"]}]}"#;
    let world = World::in_memory();
    world.go_half_way();
    world.set("curl-out.devices", OTHER_MACHINE);
    world.set("shows", "AAAAC3other");

    let ran = world.go(&|| false);

    assert_eq!(ran.ending, Ending::Failed);
    let device = world.row().unwrap().record.device_id;
    assert_eq!(device.as_ref().map(|d| d.as_str()), Some("n1"));
}

#[test]
fn a_stop_answered_before_the_first_step_ends_the_run_stopped_with_nothing_stored() {
    let world = World::in_memory();

    let ran = world.go(&|| true);

    assert_eq!(
        ran.events,
        [
            Event::Preparing,
            Event::Finished {
                ending: Ending::Stopped
            }
        ]
    );
    assert!(world.row().is_none());
}

#[test]
fn a_stop_asked_while_the_first_step_runs_ends_the_run_after_it_with_the_server_stored() {
    let world = World::in_memory();

    let ran = world.go_asking_during(0);

    assert_eq!(
        story(&ran.events),
        "start 0, done 0, start 5, done 5, Stopped"
    );
    assert!(
        !ran.events
            .iter()
            .any(|e| matches!(e, Event::Note { message } if message == LOGIN_NOTE)),
        "a stopped run does not say how to log in"
    );
    assert_eq!(world.row().unwrap().state_serial, 1);
}

#[test]
fn a_failed_apply_stores_the_state_it_wrote_and_one_that_wrote_none_stores_nothing() {
    // (what the apply does, the serial stored)
    let table = [
        ("a state was written", vec![], Some(1)),
        ("no state was written", vec!["apply-writes-nothing"], None),
    ];
    for (case, knobs, stored) in table {
        let world = World::in_memory();
        world.set("apply-fails", "the vendor said no");
        for knob in knobs {
            world.set(knob, "");
        }

        let ran = world.go(&|| false);

        assert_eq!(ran.ending, Ending::Failed, "{case}");
        assert_eq!(
            story(&ran.events),
            "start 0, failed 0, start 5, done 5, Failed",
            "{case}"
        );
        assert!(
            what_failed(&ran.events).contains("the vendor said no"),
            "{case}: {}",
            what_failed(&ran.events)
        );
        assert_eq!(world.row().map(|row| row.state_serial), stored, "{case}");
    }
}

#[test]
fn a_run_of_a_plan_that_differs_from_what_would_be_done_is_refused_saying_only_preparing() {
    let world = World::in_memory();

    let (refused, events) = world.run_a_changed_plan();

    assert!(
        refused.message.contains("run the same command again"),
        "{}",
        refused.message
    );
    assert_eq!(events, [Event::Preparing]);
    assert!(world.row().is_none());
    assert_eq!(world.applies(), 0);
}
