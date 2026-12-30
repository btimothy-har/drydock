//! `server destroy` of a server whose machine holds a volume: the release on the server, the
//! wait for Vultr to free the volume, its record, and with `--purge` its removal. Over the
//! stand-ins of `server new` and of the volume's stack; the store is in memory.

mod common;
mod engine_rig;
mod support;

use std::time::Duration;

use drydock::engine::Action;
use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::{Account, Verb};
use drydock::store::VolumeWrite;
use drydock_core::types::VolumeName;
use engine_rig::destroy::destroy_orchard;
use engine_rig::volume::{destroy_data, holding_data, holding_data_on, with_half_made_orchard};
use engine_rig::{Ran, World, orchard, orchard_name, story, what_failed};

const KEPT: &str = "Kept: volume data (40 GB, performance), now free. storage attach puts it on another server; storage destroy removes it.";

fn purge() -> Action {
    Action::Destroy {
        name: orchard_name(),
        purge: true,
    }
}

fn run(world: &World, action: &Action) -> Ran {
    let engine = world.engine();
    let plan = engine.plan(action).unwrap();
    let mut events = Vec::new();
    let ending = engine
        .run(action, &plan, &mut |e| events.push(e), &|| false)
        .unwrap();
    Ran {
        plan,
        events,
        ending,
    }
}

fn rows(ran: &Ran) -> Vec<(Account, Verb, &str)> {
    ran.plan
        .steps
        .iter()
        .map(|s| (s.account, s.verb, s.target.as_str()))
        .collect()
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

fn refreshes(world: &World) -> usize {
    let calls = world.recorded("volume-calls");
    calls
        .lines()
        .filter(|l| l.contains("-refresh-only"))
        .count()
}

#[test]
fn a_destroy_releases_the_volume_then_waits_for_it_free_and_keeps_it() {
    let world = holding_data();
    let applies = world.volume_applies();
    let before = refreshes(&world);

    let ran = run(&world, &destroy_orchard());

    assert_eq!(
        rows(&ran),
        [
            (Account::Server, Verb::Release, "volume: data"),
            (
                Account::Vultr,
                Verb::Remove,
                "server: orchard (add 0, change 0, destroy 1)"
            ),
            (Account::Tailscale, Verb::Remove, "machine: orchard"),
            (Account::Vultr, Verb::Wait, "volume: data to be free"),
            (Account::OnePassword, Verb::Record, "volume: data"),
            (Account::OnePassword, Verb::Remove, "server: orchard"),
        ]
    );
    assert_eq!(ran.ending, Ending::Done, "{}", story(&ran.events));
    assert!(world.recorded("calls").contains("ssh storage-release"));
    assert_eq!(notes(&ran.events), [KEPT]);
    let kept = world.data_row().unwrap();
    assert_eq!(kept.record.instance, None);
    assert_eq!(
        kept.record.was_on(),
        Some(&orchard_name()),
        "that its data is of orchard is still known"
    );
    assert_eq!(
        world.volume_applies(),
        applies,
        "the volume was not changed"
    );
    assert_eq!(refreshes(&world) - before, 1, "a free volume ends the wait");
    assert!(world.row().is_none());
}

// The apps have minutes to end, far longer than the tunnel connector is given.
#[test]
fn a_destroy_waits_for_a_slow_release_longer_than_for_the_connector() {
    let world = holding_data();
    world.set("release-slow", "");
    let mut engine = world.engine();
    engine.connector_window = Duration::from_millis(500);

    let ran = world.destroy_with(&engine, &|| false);

    assert_eq!(ran.ending, Ending::Done, "{}", story(&ran.events));
    assert_eq!(notes(&ran.events), [KEPT]);
}

#[test]
fn a_release_the_server_refuses_is_a_note_and_the_destroy_goes_on() {
    let world = holding_data();
    world.set("release-fails", "");

    let ran = run(&world, &destroy_orchard());

    assert_eq!(ran.ending, Ending::Done, "{}", story(&ran.events));
    assert_eq!(
        notes(&ran.events),
        [
            "volume data was not unmounted (the release on the server failed (status 1): storage: /data is in use: postgres): its filesystem is as after a power cut and is replayed when it is next mounted",
            KEPT
        ]
    );
    assert!(world.row().is_none());
}

#[test]
fn a_wait_that_gives_up_refuses_the_destroy_and_leaves_the_volume_recorded_attached() {
    let world = holding_data();
    world.set("attached-at-vultr", "inst-orchard");
    let before = refreshes(&world);

    let ran = run(&world, &destroy_orchard());

    assert_eq!(ran.ending, Ending::Failed);
    assert_eq!(refreshes(&world) - before, 12, "twelve tries");
    assert_eq!(
        what_failed(&ran.events),
        "Vultr still shows volume data attached after 12 tries: it stays recorded as attached, and the next flow reads Vultr again"
    );
    assert!(world.data_row().unwrap().record.instance.is_some());
    assert!(world.row().is_some());
}

#[test]
fn a_machine_row_refused_after_the_release_says_the_apps_stay_stopped() {
    let world = holding_data();
    world.set("apply-fails", "quota exceeded");
    world.set("apply-writes-nothing", "");

    let ran = run(&world, &destroy_orchard());

    assert_eq!(ran.ending, Ending::Failed);
    let said = what_failed(&ran.events);
    assert!(
        said.ends_with("; the apps stay stopped and /data unmounted until the next apply"),
        "{said}"
    );
}

// Only a destroy is refused: the server's other actions go on, a `server new` that finishes a
// server included.
#[test]
fn a_destroy_of_a_machine_two_volumes_are_on_is_refused() {
    let world = holding_data_on(with_half_made_orchard());
    let logs = VolumeName::try_from("logs".to_owned()).unwrap();
    let data = world.data_row().unwrap();
    let write = VolumeWrite {
        volume: logs,
        record: data.record,
        state: data.state,
    };
    world.store().write_volume(write).unwrap();

    let refused = world.engine().plan(&destroy_orchard()).unwrap_err();

    assert_eq!(
        refused.message,
        "volumes data and logs are both on this server's machine, and 1Password does not say which of them is /data: take the one that is not off in Vultr's console, then run drydock storage grow with its name and its present size, which reads Vultr again"
    );
    assert!(world.engine().plan(&orchard()).is_ok());
}

#[test]
fn a_purge_removes_the_volume_after_the_wait_and_its_record() {
    let world = holding_data();
    let applies = world.volume_applies();

    let ran = run(&world, &purge());

    assert_eq!(
        rows(&ran)[3..],
        [
            (Account::Vultr, Verb::Wait, "volume: data to be free"),
            (Account::OnePassword, Verb::Record, "volume: data"),
            (
                Account::Vultr,
                Verb::Remove,
                "volume: data (40 GB, performance)"
            ),
            (Account::OnePassword, Verb::Remove, "volume: data"),
            (Account::OnePassword, Verb::Remove, "server: orchard"),
        ]
    );
    assert_eq!(ran.ending, Ending::Done, "{}", story(&ran.events));
    assert_eq!(
        notes(&ran.events),
        ["Deleted: volume data (40 GB, performance) and all data on it. This cannot be undone."]
    );
    assert_eq!(world.volume_applies(), applies + 1);
    assert!(world.data_row().is_none());
    assert!(world.row().is_none());
}

#[test]
fn a_purge_reads_its_own_plan_and_never_removes_a_volume_attached_since_the_wait() {
    let world = holding_data();
    world.set("attached-since-refresh", "inst-other");
    let applies = world.volume_applies();

    let ran = run(&world, &purge());

    assert_eq!(ran.ending, Ending::Failed);
    assert_eq!(
        what_failed(&ran.events),
        "volume data is attached at Vultr since it was read: nothing was removed; destroy that server first"
    );
    assert_eq!(
        notes(&ran.events),
        ["volume data was not deleted, or only at Vultr: storage destroy data finishes it"]
    );
    assert_eq!(world.volume_applies(), applies, "no tofu destroy");
    assert!(world.data_row().is_some());
}

#[test]
fn a_purge_whose_wait_gives_up_deletes_nothing_and_says_so() {
    let world = holding_data();
    world.set("attached-at-vultr", "inst-orchard");
    let applies = world.volume_applies();

    let ran = run(&world, &purge());

    assert_eq!(ran.ending, Ending::Failed);
    assert_eq!(
        notes(&ran.events),
        ["volume data was not deleted: storage destroy data removes it once Vultr shows it free"]
    );
    assert_eq!(world.volume_applies(), applies, "no tofu destroy");
    assert!(world.data_row().is_some());
}

// The person deleted the volume in Vultr's console: the wait ends, the item stays as it was, and
// the server's destroy goes on, with nothing left for a purge to delete.
#[test]
fn a_wait_that_finds_vultr_no_longer_lists_the_volume_ends_and_the_destroy_goes_on() {
    for (case, action) in [("a destroy", destroy_orchard()), ("a purge", purge())] {
        let world = holding_data();
        world.set("vultr-lost-it", "");
        let applies = world.volume_applies();

        let ran = run(&world, &action);

        assert_eq!(ran.ending, Ending::Done, "{case}: {}", story(&ran.events));
        assert_eq!(
            notes(&ran.events),
            [
                "Vultr no longer has volume data: its item in 1Password is stale, and was left as it was"
            ],
            "{case}"
        );
        assert_eq!(world.volume_applies(), applies, "{case}: no tofu destroy");
        let item = world.data_row().unwrap().record;
        assert_eq!(item.instance.unwrap().as_str(), "inst-orchard", "{case}");
        assert!(world.row().is_none(), "{case}");
        let removals: Vec<usize> = (0..ran.plan.steps.len())
            .filter(|&i| ran.plan.steps[i].deletes_a_volume().is_some())
            .collect();
        let shown_done = ran.events.iter().any(
            |e| matches!(e, Event::StepDone { step } | Event::StepStarted { step } if removals.contains(step)),
        );
        assert!(
            !shown_done,
            "{case}: the item stays, so no removal row is done"
        );
    }
}

// A stop answered once the wait recorded the volume free leaves the purge undone, and says so;
// the rerun binds the volume this destroy saw, though no machine holds it any more.
#[test]
fn a_purge_stopped_after_the_volume_was_recorded_free_says_so_and_its_rerun_frees_it() {
    let world = holding_data();
    world.set("destroy-empties", "");
    let action = purge();
    let engine = world.engine();
    let plan = engine.plan(&action).unwrap();
    let mut events = Vec::new();
    let recorded_free = || {
        world
            .data_row()
            .is_some_and(|row| row.record.instance.is_none())
    };

    let stopped = engine
        .run(&action, &plan, &mut |e| events.push(e), &recorded_free)
        .unwrap();
    let ran = run(&world, &action);

    assert_eq!(stopped, Ending::Stopped, "{}", story(&events));
    assert_eq!(
        notes(&events),
        ["volume data was not deleted, or only at Vultr: storage destroy data finishes it"]
    );
    assert_eq!(ran.ending, Ending::Done, "{}", story(&ran.events));
    assert_eq!(
        notes(&ran.events),
        [
            KEPT,
            "volume data was not deleted: the machine it was on went in an earlier run, so this run only freed it; storage destroy data removes it"
        ]
    );
    assert!(world.data_row().is_some());
    assert!(world.row().is_none());
}

// A destroy that ended after its machine rows is finished by its rerun: the volume this destroy
// saw is waited for and recorded free, never purged, and the note's storage destroy then removes
// it. So is one whose machine apply left the machine in the state with no outputs.
#[test]
fn a_destroy_run_again_after_its_machine_went_frees_the_volume_for_storage_destroy() {
    let unpurged = "volume data was not deleted: the machine it was on went in an earlier run, so this run only freed it; storage destroy data removes it";
    let cases = [
        ("a destroy", destroy_orchard(), true, vec![KEPT]),
        ("a purge", purge(), true, vec![KEPT, unpurged]),
        (
            "a destroy cut half way",
            destroy_orchard(),
            false,
            vec![KEPT],
        ),
        ("a purge cut half way", purge(), false, vec![KEPT, unpurged]),
    ];
    for (case, action, machine_went, said) in cases {
        let world = holding_data();
        if machine_went {
            world.set("destroy-empties", "");
        }
        world.set("attached-at-vultr", "inst-orchard");
        let stopped = run(&world, &action);
        world.set("attached-at-vultr", "");

        let ran = run(&world, &action);

        assert_eq!(stopped.ending, Ending::Failed, "{case}");
        let volume_rows: Vec<_> = rows(&ran)
            .into_iter()
            .filter(|(_, _, target)| target.starts_with("volume: "))
            .collect();
        assert_eq!(
            volume_rows,
            [
                (
                    Account::OnePassword,
                    Verb::Record,
                    "volume: data (left by an earlier run)"
                ),
                (Account::Vultr, Verb::Wait, "volume: data to be free"),
                (Account::OnePassword, Verb::Record, "volume: data"),
            ],
            "{case}"
        );
        assert_eq!(ran.ending, Ending::Done, "{case}: {}", story(&ran.events));
        assert_eq!(notes(&ran.events), said, "{case}");
        assert_eq!(world.data_row().unwrap().record.instance, None, "{case}");
        assert!(world.row().is_none(), "{case}");

        let removed = world.volume(&destroy_data()).unwrap();

        assert_eq!(removed.ending, Ending::Done, "{case}");
        assert!(world.data_row().is_none(), "{case}");
    }
}
