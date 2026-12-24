//! `server destroy` as the engine does it: what it plans, what it takes out of Tailscale and the
//! store, and when it stores a state. Over the stand-ins of `server new`; no account is read and
//! no machine is removed. The apps' addresses, public apps and the tunnel connector are in
//! engine_destroy_addresses; the calls to 1Password and the apps' login keys are in
//! engine_destroy_apps; what a destroy that did not finish leaves is in engine_destroy_killed.

mod common;
mod engine_rig;
mod support;

use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::{Account, Plan, Verb};
use engine_rig::destroy::{destroy_orchard, step, tailscale_then_the_item};
use engine_rig::{World, orchard_name, story, what_failed};

const DONE: &str = "start 0, done 0, start 1, done 1, start 2, done 2, Done";
const BY_HAND: &str = "start 0, done 0, start 1, by hand 1, start 2, done 2, Done";

fn made() -> World {
    World::in_memory().made_for_a_destroy()
}

fn plan_said(world: &World) -> String {
    let planned = world.engine().plan(&destroy_orchard());
    planned.map_or_else(|e| e.message, |_| "planned".to_owned())
}

fn notes(events: &[Event]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Note { message } => Some(message.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_destroy_plan_removes_the_server_then_its_machine_from_tailscale_then_its_item() {
    let world = made();

    let plan = world.engine().plan(&destroy_orchard()).unwrap();

    let [machine, item] = tailscale_then_the_item();
    let expected = Plan {
        title: "Remove server orchard (sgp, vc2-1c-2gb)".to_owned(),
        steps: vec![
            step(
                Account::Vultr,
                Verb::Remove,
                "server: orchard (add 0, change 0, destroy 1)",
            ),
            machine,
            item,
        ],
    };
    assert_eq!(plan, expected);
    let asked = world.recorded("tofu-args");
    assert!(
        asked.contains("-destroy"),
        "tofu was not asked to plan a destroy: {asked}"
    );
    let last = &plan.steps[2];
    let words = format!(
        "{} {} {}",
        last.account.place(&orchard_name()),
        last.verb,
        last.target
    );
    assert_eq!(words, "1Password remove server: orchard");
}

#[test]
fn a_destroy_plan_changes_nothing_and_asks_tailscale_nothing() {
    let world = made();

    world.engine().plan(&destroy_orchard()).unwrap();

    assert!(world.row().is_some());
    assert_eq!(world.applies(), 1, "only the making applied");
    assert_eq!(world.recorded("device-removed"), "");
    assert!(world.workdir.lock().is_ok(), "the lock is free again");
}

#[test]
fn a_destroy_removes_only_the_machine_the_record_holds_and_takes_the_server_out_of_the_store() {
    // Tailscale lists the machine of the record and another one of the same name and tag.
    const TWO: &str = r#"{"devices":[{"nodeId":"n1","hostname":"orchard","tags":["tag:drydock-server"]},{"nodeId":"n2","hostname":"orchard","tags":["tag:drydock-server"]}]}"#;
    for (case, devices) in [("one machine", None), ("two machines", Some(TWO))] {
        let world = made();
        if let Some(devices) = devices {
            world.set("curl-out.devices", devices);
        }

        let ran = world.destroy();

        assert_eq!(story(&ran.events), DONE, "{case}");
        assert_eq!(
            world.recorded("device-removed"),
            "https://api.tailscale.com/api/v2/device/n1\n",
            "{case}"
        );
        assert!(world.row().is_none(), "{case}");
        assert_eq!(
            notes(&ran.events),
            Vec::<&str>::new(),
            "{case}: no note, and no line to log in"
        );
    }
}

#[test]
fn a_destroy_that_cannot_take_the_machine_out_of_tailscale_says_so_and_still_forgets_the_server() {
    const ANOTHER: &str =
        r#"{"devices":[{"nodeId":"n9","hostname":"orchard","tags":["tag:drydock-server"]}]}"#;
    const OTHER_TAG: &str =
        r#"{"devices":[{"nodeId":"n1","hostname":"orchard","tags":["tag:other"]}]}"#;
    type Setup = fn(&World);
    // (what is the matter, what the stand-in does, the story, the last note)
    let rows: [(&str, Setup, &str, &str); 5] = [
        (
            "no machine of the name",
            |w| w.set("curl-out.devices", r#"{"devices":[]}"#),
            DONE,
            "no machine named orchard with the tag tag:drydock-server was on the tailnet",
        ),
        (
            "a machine that carries another tag",
            |w| w.set("curl-out.devices", OTHER_TAG),
            DONE,
            "no machine named orchard with the tag tag:drydock-server was on the tailnet",
        ),
        (
            "a machine of the name that is not the recorded one",
            |w| w.set("curl-out.devices", ANOTHER),
            BY_HAND,
            "Tailscale lists machines named orchard with the tag tag:drydock-server, and none is the machine recorded for this server: in Tailscale's console, remove only a machine no other server uses",
        ),
        (
            "a list Tailscale refuses",
            |w| w.unset("curl-out.devices"),
            BY_HAND,
            "remove machine orchard by hand in Tailscale's console (Tailscale refused the device list",
        ),
        (
            "a removal Tailscale refuses",
            |w| w.unset("curl-out.remove"),
            BY_HAND,
            "remove machine orchard by hand in Tailscale's console (Tailscale refused to remove the machine",
        ),
    ];
    for (case, setup, expected_story, note) in rows {
        let world = made();
        setup(&world);

        let ran = world.destroy();

        assert_eq!(story(&ran.events), expected_story, "{case}");
        let last = notes(&ran.events).last().copied().unwrap_or_default();
        assert!(last.starts_with(note), "{case}: {last}");
        assert!(world.row().is_none(), "{case}");
    }
}

#[test]
fn a_stop_asked_before_the_first_step_of_a_destroy_changes_nothing() {
    let world = made();

    let ran = world.destroy_with(&world.engine(), &|| true);

    assert_eq!(
        ran.events,
        [
            Event::Preparing,
            Event::Finished {
                ending: Ending::Stopped
            }
        ]
    );
    assert!(world.row().is_some());
    assert_eq!(world.applies(), 1, "only the making applied");
}

#[test]
fn a_name_that_was_destroyed_makes_a_server_again() {
    let world = made();
    world.destroy();
    world.unset("plan-summary");

    let made_again = world.go(&|| false);

    assert_eq!(made_again.ending, Ending::Done);
    assert_eq!(
        made_again.plan.steps[2].target, "admin login",
        "no host key of the earlier server is trusted"
    );
    assert_eq!(
        world.row().unwrap().state_serial,
        1,
        "the state starts again"
    );
}

#[test]
fn a_destroy_of_a_server_the_store_does_not_hold_is_refused_before_anything_is_done() {
    let world = World::in_memory();

    let refused = world.engine().plan(&destroy_orchard()).unwrap_err();

    assert_eq!(refused.message, "1Password holds no server named orchard");
    assert_eq!(world.recorded("tofu-args"), "", "tofu was not started");
    assert!(!world.server_folder_exists());
}

#[test]
fn a_destroy_whose_apply_succeeds_stores_no_state() {
    // Over a store that refuses every write, only a destroy that writes nothing ends done.
    let world = made().refusing_writes("1Password said no");

    let ran = world.destroy();

    assert_eq!(story(&ran.events), DONE);
    assert!(world.row().is_none());
}

#[test]
fn a_failed_apply_stores_the_state_it_wrote_and_one_that_wrote_none_stores_nothing() {
    // (what the apply does, whether the store then refuses every write, the serial it holds after)
    let table = [
        ("a state was written", vec![], false, 2),
        (
            "no state was written",
            vec!["apply-writes-nothing"],
            true,
            1,
        ),
    ];
    for (case, knobs, refuses, stored) in table {
        let mut world = made();
        if refuses {
            world = world.refusing_writes("1Password said no");
        }
        world.set("apply-fails", "the vendor said no");
        for knob in knobs {
            world.set(knob, "");
        }

        let ran = world.destroy();

        assert_eq!(
            story(&ran.events),
            "start 0, failed 0, start 2, done 2, Failed",
            "{case}"
        );
        let said = what_failed(&ran.events);
        assert!(said.contains("the vendor said no"), "{case}: {said}");
        assert!(
            !said.contains("1Password said no"),
            "{case}: the store was written to: {said}"
        );
        assert_eq!(
            world.row().map(|row| row.state_serial),
            Some(stored),
            "{case}"
        );
        assert_eq!(
            world.recorded("device-removed"),
            "",
            "{case}: the machine may still be there"
        );
    }
}

#[test]
fn a_folder_is_gone_when_a_plan_or_a_destroy_ends_any_way_that_keeps_no_state() {
    type Way = fn(&World) -> String;
    // (what happened, what the action does, what it came to)
    let rows: [(&str, Way, &str); 8] = [
        ("a plan", plan_said, "planned"),
        ("a run to its end", |w| story(&w.destroy().events), "Done"),
        (
            "a stop before the first step",
            |w| story(&w.destroy_with(&w.engine(), &|| true).events),
            "Stopped",
        ),
        (
            "a failing apply that wrote a state",
            |w| {
                w.set("apply-fails", "no");
                story(&w.destroy().events)
            },
            "Failed",
        ),
        (
            "a failing apply that wrote none",
            |w| {
                w.set("apply-fails", "no");
                w.set("apply-writes-nothing", "");
                story(&w.destroy().events)
            },
            "Failed",
        ),
        (
            "a plan OpenTofu fails",
            |w| {
                w.plans_fail();
                plan_said(w)
            },
            "tofu plan failed",
        ),
        (
            "a removal Tailscale refuses",
            |w| {
                w.unset("curl-out.remove");
                story(&w.destroy().events)
            },
            "by hand 1",
        ),
        (
            "a server the store lacks",
            |w| {
                w.store().forget(&orchard_name()).unwrap();
                plan_said(w)
            },
            "holds no server",
        ),
    ];
    for (case, way, said) in rows {
        let world = made();

        let came = way(&world);

        assert!(came.contains(said), "{case}: {came}");
        assert!(!world.server_folder_exists(), "{case}");
        assert_eq!(world.state_like_files(), Vec::<String>::new(), "{case}");
    }
}
