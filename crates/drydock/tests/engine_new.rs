//! `server new` as the engine does it: the order of its steps, what it stores, and what stops
//! it or fails it. Stand-ins for `tofu`, `ssh` and `curl`; no account is read, no machine made.

mod common;
mod engine_rig;
mod support;

use drydock::engine::Action;
use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::{Account, Step, Verb};
use drydock_core::types::{Package, Profile};
use engine_rig::{NEW_DONE as DONE, REPLACE_MACHINE, World, orchard_name, story, what_failed};

const LOGIN_NOTE: &str = "to log in, run ssh admin@orchard";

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
fn a_second_run_over_a_held_server_logs_in_trusting_the_recorded_host_key_only() {
    let world = World::in_memory();
    world.go(&|| false);

    let ran = world.go(&|| false);

    assert_eq!(ran.plan.steps[1].target, "admin login (host key known)");
    assert_eq!(ran.ending, Ending::Done);
    assert_eq!(
        world.recorded("known-hosts-seen"),
        "orchard.example-tailnet.ts.net ssh-ed25519 AAAAC3first\n"
    );
}

#[test]
fn a_server_that_shows_another_host_key_than_the_recorded_one_fails_the_login() {
    let world = World::in_memory();
    world.go(&|| false);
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

// A replace leaves the old machine's device on the tailnet unless it is removed: the new machine
// would join as another name and the wait would be answered by the old device. So the Vultr step
// removes it, right before the apply, by the id the record holds, and the new machine joins under
// the name; the id of the new machine, which Tailscale lists as n2, replaces it in the record.
#[test]
fn replacing_the_machine_of_a_held_server_logs_in_afresh_and_records_the_new_host_key() {
    let world = World::in_memory().tailscale_removes_devices();
    world.go(&|| false);
    world.set("plan-summary", REPLACE_MACHINE);
    world.set("devices-after-removal", JOINED_AS_N2);
    world.set("shows", "AAAAC3second");

    let ran = world.go(&|| false);

    let shape: Vec<_> = ran.plan.steps.iter().map(|s| (s.account, s.verb)).collect();
    assert_eq!(
        shape,
        [
            (Account::Vultr, Verb::Replace),
            (Account::Tailscale, Verb::Wait),
            (Account::Server, Verb::Check),
            (Account::Server, Verb::Install),
            (Account::Server, Verb::Install),
            (Account::OnePassword, Verb::Record),
        ]
    );
    assert_eq!(
        ran.plan.steps[0].target,
        "server: orchard (add 1, change 0, destroy 1)"
    );
    assert_eq!(
        ran.plan.steps[0].footnote.as_deref(),
        Some("orchard is offline until the new machine joins")
    );
    assert_eq!(ran.plan.steps[2].target, "admin login");
    assert_eq!(ran.ending, Ending::Done);
    assert_eq!(
        world.recorded("device-removed"),
        "https://api.tailscale.com/api/v2/device/n1\n"
    );
    assert_eq!(
        world.host_key().as_deref(),
        Some("ssh-ed25519 AAAAC3second")
    );
    assert_eq!(
        world
            .row()
            .unwrap()
            .record
            .device_id
            .as_ref()
            .map(|d| d.as_str()),
        Some("n2")
    );
}

fn new_with(given: Option<&[&str]>, extra: Option<&[&str]>) -> Action {
    Action::New {
        name: orchard_name(),
        region: None,
        size: None,
        storage: None,
        profiles: given.map(|g| {
            g.iter()
                .map(|w| Profile::try_from(w.to_string()).unwrap())
                .collect()
        }),
        packages: extra.map(|e| {
            e.iter()
                .map(|w| Package::try_from(w.to_string()).unwrap())
                .collect()
        }),
    }
}

const JOINED_AS_N2: &str =
    r#"{"devices":[{"nodeId":"n2","hostname":"orchard","tags":["tag:drydock-server"]}]}"#;
const GIT_SET: &str = "[user]\n\tname = Test One\n\temail = test1@example.com\n";

// A server made with the lists desk, identity and jq, whose next `server new` replaces its machine
// by one that holds nothing until a run gives it.
fn held_for_a_replace() -> World {
    let world = World::in_memory().tailscale_removes_devices();
    world.git_has(GIT_SET);
    world.go_with(
        &new_with(Some(&["desk", "identity"]), Some(&["jq"])),
        &|| false,
    );
    world.set("plan-summary", REPLACE_MACHINE);
    world.set("devices-after-removal", JOINED_AS_N2);
    world.set("apply-wipes-server", "");
    world.set("apply-settles", "");
    world
}

// A replace destroys the old machine and the lists kept on it, so its plan reads them first and the
// new machine is switched to them; a list the run gives replaces that one. An old machine that does
// not answer is no reason to refuse: the plan says on the toolchain row that its lists could not be
// read, and the new machine takes the run's.
#[test]
fn a_replace_switches_the_new_machine_to_the_old_ones_lists_or_says_they_could_not_be_read() {
    let unread = "the profiles and packages orchard holds could not be read (No response from orchard. Check it is online, then run again): its toolchain gets only those this run gives";
    // (case, the replace's lists, the old machine answers, the new machine's lists file, its
    // switch row, the note on that row)
    type Case<'c> = (
        &'c str,
        Option<&'c [&'c str]>,
        bool,
        &'c str,
        &'c str,
        Option<&'c str>,
    );
    let cases: [Case; 3] = [
        (
            "no list given",
            None,
            true,
            "{\n  \"profiles\": [\n    \"desk\",\n    \"identity\"\n  ],\n  \"packages\": [\n    \"jq\"\n  ]\n}\n",
            "toolchain: base, private, desk, identity · versions from 17 Dec",
            None,
        ),
        (
            "packages given",
            Some(&["ripgrep"]),
            true,
            "{\n  \"profiles\": [\n    \"desk\",\n    \"identity\"\n  ],\n  \"packages\": [\n    \"ripgrep\"\n  ]\n}\n",
            "toolchain: base, private, desk, identity · versions from 17 Dec",
            None,
        ),
        (
            "the old machine does not answer",
            None,
            false,
            "{}\n",
            "toolchain: base, private · versions from 17 Dec",
            Some(unread),
        ),
    ];
    for (case, extra, answers, file, target, note) in cases {
        let world = held_for_a_replace();
        if !answers {
            world.unset("applied");
            world.set("old-machine-offline", "");
        }

        let ran = world.go_with(&new_with(None, extra), &|| false);

        assert_eq!(ran.ending, Ending::Done, "{case}");
        let switch = ran
            .plan
            .steps
            .iter()
            .find(|s| s.applies_the_toolchain())
            .unwrap();
        assert_eq!(switch.target, target, "{case}");
        assert_eq!(switch.footnote.as_deref(), note, "{case}");
        assert_eq!(world.recorded("server-lists"), file, "{case}");
        let git_set = ran.plan.steps.iter().any(Step::records_git);
        assert_eq!(git_set, answers, "{case}");
        assert_eq!(
            world.recorded("server-gitconfig") == GIT_SET,
            answers,
            "{case}"
        );
    }
}

// The lists a replace carries are on no machine from its apply until its new machine is given them:
// a run that ends between says how to give them again, and one whose switch failed after they were
// written leaves them there for the rerun.
#[test]
fn a_replace_that_ends_before_its_switch_says_how_to_give_the_lists_and_its_rerun_keeps_them() {
    let give = "orchard's new machine may not hold its profiles and packages yet: to give them, run drydock server new orchard --profile desk --profile identity --package jq";
    let carried = "{\n  \"profiles\": [\n    \"desk\",\n    \"identity\"\n  ],\n  \"packages\": [\n    \"jq\"\n  ]\n}\n";
    // (case, the switch fails (else the run stops after the apply), the rerun's lists)
    type Case<'c> = (&'c str, bool, Option<&'c [&'c str]>, Option<&'c [&'c str]>);
    let cases: [Case; 2] = [
        (
            "stopped after the apply",
            false,
            Some(&["desk", "identity"]),
            Some(&["jq"]),
        ),
        ("the switch fails", true, None, None),
    ];
    for (case, fails, given, extra) in cases {
        let world = held_for_a_replace();
        let ran = if fails {
            world.set("toolchain-fails", "error: builder failed\n");
            world.go(&|| false)
        } else {
            world.go_asking_during(1)
        };
        if fails {
            world.unset("toolchain-fails");
        }

        let notes: Vec<&str> = (ran.events.iter())
            .filter_map(|e| match e {
                Event::Note { message } => Some(message.as_str()),
                _ => None,
            })
            .collect();
        assert!(notes.contains(&give), "{case}: {notes:?}");
        let again = world.go_with(&new_with(given, extra), &|| false);
        assert_eq!(again.ending, Ending::Done, "{case}");
        assert_eq!(world.recorded("server-lists"), carried, "{case}");
    }
}

// The old machine is still alive when the apply fails, and its device is gone: the rerun plans the
// replace again, finds no device to remove, says so, and goes on.
#[test]
fn a_replace_run_again_after_its_apply_failed_finds_no_device_and_goes_on() {
    let world = World::in_memory().tailscale_removes_devices();
    world.go(&|| false);
    world.set("plan-summary", REPLACE_MACHINE);
    world.set("apply-fails", "the vendor said no");
    let failed = world.go(&|| false);
    assert_eq!(failed.ending, Ending::Failed);
    world.unset("apply-fails");
    world.unset("applied"); // the removal took the device off the tailnet; the stand-in apply put it back

    let rerun = world.go(&|| false);

    assert_eq!(rerun.plan.steps[0].verb, Verb::Replace);
    assert_eq!(rerun.ending, Ending::Done);
    let said: Vec<_> = rerun
        .events
        .iter()
        .filter_map(|e| match e {
            Event::Note { message } => Some(message.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        said[0],
        "no machine named orchard with the tag tag:drydock-server was on the tailnet"
    );
}

// A device that was not taken off the tailnet would answer the wait for the new machine: the run
// stops before the apply, which a destroy, with no machine to wait for, does not. A device that
// is not the recorded one is not taken off: it can be another vault's machine of the name. And
// the recorded one is not taken off while another of the name stays: the new machine would be
// taken for that one.
#[test]
fn a_replace_whose_old_device_cannot_be_removed_stops_before_the_apply() {
    const ANOTHER: &str =
        r#"{"devices":[{"nodeId":"n9","hostname":"orchard","tags":["tag:drydock-server"]}]}"#;
    const BESIDE: &str = r#"{"devices":[{"nodeId":"n1","hostname":"orchard","tags":["tag:drydock-server"]},{"nodeId":"n9","hostname":"orchard","tags":["tag:drydock-server"]}]}"#;
    type Setup = fn(&World);
    // (what is the matter, what the stand-in does, how the failure starts)
    let rows: [(&str, Setup, &str); 3] = [
        (
            "a removal Tailscale refuses",
            |w| w.unset("curl-out.remove"),
            "remove machine orchard by hand in Tailscale's console (Tailscale refused to remove the machine",
        ),
        (
            "a machine of the name that is not the recorded one",
            |w| w.set("curl-out.devices", ANOTHER),
            "Tailscale lists machines named orchard with the tag tag:drydock-server, and none is the machine recorded for this server",
        ),
        (
            "another machine of the name beside the recorded one",
            |w| w.set("curl-out.devices", BESIDE),
            "Tailscale lists machines named orchard with the tag tag:drydock-server, besides the one recorded for this server",
        ),
    ];
    for (case, setup, start) in rows {
        let world = World::in_memory().tailscale_removes_devices();
        world.go(&|| false);
        world.set("plan-summary", REPLACE_MACHINE);
        setup(&world);
        let serial = world.row().unwrap().state_serial;

        let ran = world.go(&|| false);

        assert_eq!(ran.ending, Ending::Failed, "{case}");
        let failed = what_failed(&ran.events);
        assert!(failed.starts_with(start), "{case}: {failed}");
        assert!(
            failed.ends_with(", then run this again: the machine has not been replaced"),
            "{case}: {failed}"
        );
        assert_eq!(world.applies(), 1, "{case}: the replace was not applied");
        assert_eq!(world.row().unwrap().state_serial, serial, "{case}");
        assert!(!world.server_folder_exists(), "{case}");
    }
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
        for devices in lists {
            if let Some(devices) = devices {
                world.set("curl-out.devices", devices);
            }

            let ran = world.go(&|| false);

            assert_eq!(ran.ending, Ending::Done, "{case}");
        }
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
    world.go(&|| false);
    world.set("curl-out.devices", OTHER_MACHINE);
    world.set("shows", "AAAAC3other");

    let ran = world.go(&|| false);

    assert_eq!(ran.ending, Ending::Failed);
    let device = world.row().unwrap().record.device_id;
    assert_eq!(device.as_ref().map(|d| d.as_str()), Some("n1"));
}

#[test]
fn a_replace_stopped_after_its_apply_leaves_the_record_without_the_id_of_the_removed_machine() {
    let world = World::in_memory().tailscale_removes_devices();
    world.go(&|| false);
    world.set("plan-summary", REPLACE_MACHINE);

    let ran = world.go_asking_during(0);

    assert_eq!(ran.ending, Ending::Stopped);
    assert_eq!(world.row().unwrap().record.device_id, None);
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
