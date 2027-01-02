//! A volume's actions as the engine plans and runs them over its own stack: the rows, the calls
//! of the stack, what 1Password holds after, and a run cut short and run again. Stand-ins for
//! `tofu`, `ssh`, `curl` and, where a run is killed, `op`.

mod common;
mod engine_rig;
mod support;

use drydock::engine::event::Ending;
use drydock::engine::plan::{Account, Verb};
use drydock::engine::{Action, VolumeAction};
use drydock::model::VolumeFile;
use drydock::store::VolumeWrite;
use drydock_core::types::{VolumeKind, VolumeName};
use engine_rig::volume::*;
use engine_rig::{World, orchard_name, what_failed};

const KILLED_RUN: &str = "the_volume_run_that_the_kill_test_starts";

fn rows(ran: &VolumeRan) -> Vec<(Account, Verb, &str)> {
    ran.plan
        .steps
        .iter()
        .map(|s| (s.account, s.verb, s.target.as_str()))
        .collect()
}

#[test]
fn planning_a_volume_action_reads_no_vendor_and_writes_nothing() {
    let world = World::in_memory();

    let plan = world.engine().plan_volume(&new_data(40)).unwrap();

    assert_eq!(plan.title, "New volume data (40 GB, performance)");
    assert_eq!(
        plan.steps
            .iter()
            .map(|s| (s.account, s.verb, s.target.as_str(), s.undo.as_deref()))
            .collect::<Vec<_>>(),
        [
            (
                Account::Vultr,
                Verb::Create,
                "volume: data (40 GB, performance)",
                Some("drydock storage destroy data")
            ),
            (Account::OnePassword, Verb::Record, "volume: data", None),
        ]
    );
    assert_eq!(world.recorded("volume-calls"), "");
    assert!(world.data_row().is_none());
    assert!(!world.work.join("volumes/data").exists());
}

#[test]
fn each_volume_action_does_its_rows_and_its_calls_and_leaves_its_record_in_1password() {
    let grow = vec!["init", "apply -refresh-only", "plan", "show", "apply"];
    let cases = [
        (
            "new",
            no_volume as fn(&World),
            None,
            new_data(40),
            vec![
                (
                    Account::Vultr,
                    Verb::Create,
                    "volume: data (40 GB, performance)",
                ),
                (Account::OnePassword, Verb::Record, "volume: data"),
            ],
            free_data(40),
            vec!["init", "plan", "show", "apply"],
        ),
        (
            "new standard",
            no_volume,
            None,
            VolumeAction::New {
                name: VolumeName::try_from("data".to_owned()).unwrap(),
                size_gb: 40,
                kind: VolumeKind::Standard,
                region: None,
            },
            vec![
                (
                    Account::Vultr,
                    Verb::Create,
                    "volume: data (40 GB, standard)",
                ),
                (Account::OnePassword, Verb::Record, "volume: data"),
            ],
            VolumeFile {
                kind: VolumeKind::Standard,
                ..free_data(40)
            },
            vec!["init", "plan", "show", "apply"],
        ),
        (
            "attach",
            data_free,
            None,
            attach_data_to("orchard"),
            vec![
                (
                    Account::Vultr,
                    Verb::Change,
                    "volume: data (attach to orchard)",
                ),
                (Account::OnePassword, Verb::Record, "volume: data"),
                (Account::Server, Verb::Mount, "volume: data"),
            ],
            data_on_orchard(40),
            vec![
                "init",
                "apply -refresh-only",
                "plan -var=attached_to=inst-orchard",
                "show",
                "apply",
            ],
        ),
        (
            "grow of an attached volume",
            data_attached,
            None,
            grow_data(80),
            vec![
                (
                    Account::Vultr,
                    Verb::Change,
                    "volume: data (40 GB to 80 GB)",
                ),
                (Account::OnePassword, Verb::Record, "volume: data"),
                (Account::Server, Verb::Change, "volume: data"),
            ],
            data_on_orchard(80),
            grow.clone(),
        ),
        (
            "grow to the size Vultr lists",
            data_free,
            None,
            grow_data(40),
            vec![
                (
                    Account::Vultr,
                    Verb::Change,
                    "volume: data (40 GB to 40 GB)",
                ),
                (Account::OnePassword, Verb::Record, "volume: data"),
            ],
            free_data(40),
            vec!["init", "apply -refresh-only"],
        ),
        (
            "grow by exactly 5 GB",
            data_free,
            None,
            grow_data(45),
            vec![
                (
                    Account::Vultr,
                    Verb::Change,
                    "volume: data (40 GB to 45 GB)",
                ),
                (Account::OnePassword, Verb::Record, "volume: data"),
            ],
            free_data(45),
            grow.clone(),
        ),
        (
            "grow of a volume Vultr lists on another instance than recorded",
            data_attached,
            Some(("attached-at-vultr", "inst-grove")),
            grow_data(80),
            vec![
                (
                    Account::Vultr,
                    Verb::Change,
                    "volume: data (40 GB to 80 GB)",
                ),
                (Account::OnePassword, Verb::Record, "volume: data"),
                (Account::Server, Verb::Change, "volume: data"),
            ],
            data_on_grove(80),
            grow,
        ),
        (
            "grow Vultr already made, as a killed run leaves it",
            data_free,
            Some(("size-at-vultr", "80")),
            grow_data(80),
            vec![
                (
                    Account::Vultr,
                    Verb::Change,
                    "volume: data (40 GB to 80 GB)",
                ),
                (Account::OnePassword, Verb::Record, "volume: data"),
            ],
            free_data(80),
            vec!["init", "apply -refresh-only"],
        ),
        (
            "attach of a volume recorded on an instance Vultr no longer lists it on",
            data_moved_to_grove,
            Some(("attached-at-vultr", "")),
            attach_data_to("orchard"),
            vec![
                (
                    Account::Vultr,
                    Verb::Change,
                    "volume: data (attach to orchard)",
                ),
                (Account::OnePassword, Verb::Record, "volume: data"),
                (Account::Server, Verb::Mount, "volume: data"),
            ],
            data_on_orchard(45),
            vec![
                "init",
                "apply -refresh-only",
                "plan -var=attached_to=inst-orchard",
                "show",
                "apply",
            ],
        ),
        (
            "attach Vultr already made, as a killed run leaves it",
            data_free,
            Some(("attached-at-vultr", "inst-orchard")),
            attach_data_to("orchard"),
            vec![
                (
                    Account::Vultr,
                    Verb::Change,
                    "volume: data (attach to orchard)",
                ),
                (Account::OnePassword, Verb::Record, "volume: data"),
                (Account::Server, Verb::Mount, "volume: data"),
            ],
            data_on_orchard(40),
            vec!["init", "apply -refresh-only"],
        ),
        (
            "attach of a volume whose label was renamed in Vultr's console",
            data_free,
            Some(("plan-changes", "label")),
            attach_data_to("orchard"),
            vec![
                (
                    Account::Vultr,
                    Verb::Change,
                    "volume: data (attach to orchard)",
                ),
                (Account::OnePassword, Verb::Record, "volume: data"),
                (Account::Server, Verb::Mount, "volume: data"),
            ],
            data_on_orchard(40),
            vec![
                "init",
                "apply -refresh-only",
                "plan -var=attached_to=inst-orchard",
                "show",
                "apply",
            ],
        ),
        (
            "new whose volume Vultr made other than asked",
            no_volume,
            Some(("vultr-makes-size", "50")),
            new_data(40),
            vec![
                (
                    Account::Vultr,
                    Verb::Create,
                    "volume: data (40 GB, performance)",
                ),
                (Account::OnePassword, Verb::Record, "volume: data"),
            ],
            free_data(50),
            vec!["init", "plan", "show", "apply"],
        ),
    ];
    for (case, setup, knob, action, expected, record, calls) in cases {
        let world = with_orchard();
        setup(&world);
        if let Some((knob, text)) = knob {
            world.set(knob, text);
        }
        let before = world.volume_calls().len();

        let ran = world.volume(&action).unwrap();

        assert_eq!(rows(&ran), expected, "{case}");
        assert_eq!(
            ran.ending,
            Ending::Done,
            "{case}: {}",
            what_failed(&ran.events)
        );
        assert_eq!(world.data_row().map(|r| r.record), Some(record), "{case}");
        assert_eq!(world.volume_calls()[before..], calls, "{case}");
    }
}

#[test]
fn a_volume_vultr_lists_free_or_no_longer_lists_is_destroyed_and_forgotten() {
    let destroyed = vec![
        "init",
        "apply -refresh-only",
        "plan -destroy",
        "show",
        "apply",
    ];
    let cases = [
        ("free", data_free as fn(&World), None, destroyed.clone()),
        (
            "recorded on an instance Vultr no longer lists it on",
            data_moved_to_grove,
            Some("attached-at-vultr"),
            destroyed.clone(),
        ),
        (
            "left without the volume by an earlier run while Vultr still lists it",
            data_lost_in_the_folder_alone,
            None,
            destroyed,
        ),
    ];
    for (case, setup, knob, calls) in cases {
        let world = with_orchard();
        setup(&world);
        if let Some(knob) = knob {
            world.set(knob, "");
        }
        let size = world.data_row().unwrap().record.size_gb;
        let before = world.volume_calls().len();

        let ran = world.volume(&destroy_data()).unwrap();

        assert_eq!(
            rows(&ran),
            [
                (
                    Account::Vultr,
                    Verb::Remove,
                    format!("volume: data ({size} GB, performance)").as_str()
                ),
                (Account::OnePassword, Verb::Remove, "volume: data"),
            ],
            "{case}"
        );
        assert_eq!(ran.ending, Ending::Done, "{case}");
        assert!(world.data_row().is_none(), "{case}");
        assert!(!world.work.join("volumes/data").exists(), "{case}");
        assert_eq!(world.volume_calls()[before..], calls, "{case}");
    }
}

// The folder's state without the volume is the only evidence that the destroy's own apply
// removed it: a refresh that fails, or a forget 1Password refuses, leaves it there for the rerun.
#[test]
fn a_destroy_after_its_own_delete_keeps_the_state_without_the_volume_until_1password_forgets_it() {
    let cases = [
        ("the refresh fails", "refresh-fails", None),
        (
            "1Password refuses to forget the volume",
            "vultr-lost-it",
            Some("1Password is unreachable"),
        ),
    ];
    for (case, knob, refuses) in cases {
        let world = with_orchard();
        data_lost_in_the_folder_alone(&world);
        let state = world.work.join("volumes/data/terraform.tfstate");
        let left = std::fs::read(&state).unwrap();
        let world = match refuses {
            Some(said) => world.refusing_writes(said),
            None => world,
        };
        world.set(knob, "");

        let ran = world.volume(&destroy_data()).unwrap();

        assert_eq!(ran.ending, Ending::Failed, "{case}");
        assert_eq!(std::fs::read(&state).ok(), Some(left), "{case}");
        assert!(world.data_row().is_some(), "{case}");
    }
}

#[test]
fn a_folder_state_that_lost_the_volume_is_not_stored_outside_a_destroy() {
    let world = with_orchard();
    data_free(&world);
    let world = world.refusing_writes("1Password is unreachable");
    world.volume(&destroy_data()).unwrap();
    world.mend();
    let calls = world.volume_calls().len();

    let refused = world.volume(&grow_data(80)).err().map(|e| e.message);

    assert_eq!(
        refused,
        Some(format!(
            "{} holds a state of volume data without the volume, though 1Password's has it: it is not stored; move the folder aside, then run this again",
            world.work.join("volumes/data").display()
        ))
    );
    assert_eq!(world.volume_calls().len(), calls);
    assert_eq!(world.data_row().unwrap().record, free_data(40));
}

#[test]
fn a_run_killed_between_vultr_and_1password_is_finished_by_the_next_run() {
    let left = (
        Account::OnePassword,
        Verb::Record,
        "volume: data (left by an earlier run)",
    );
    let cases = [
        (
            "new",
            no_volume as fn(&World),
            new_data(40),
            vec![left],
            Some(free_data(40)),
            1,
        ),
        (
            "attach",
            data_free,
            attach_data_to("orchard"),
            vec![
                left,
                (
                    Account::Vultr,
                    Verb::Change,
                    "volume: data (attach to orchard)",
                ),
                (Account::OnePassword, Verb::Record, "volume: data"),
                (Account::Server, Verb::Mount, "volume: data"),
            ],
            Some(data_on_orchard(40)),
            2,
        ),
        (
            "grow",
            data_free,
            grow_data(80),
            vec![
                left,
                (
                    Account::Vultr,
                    Verb::Change,
                    "volume: data (80 GB to 80 GB)",
                ),
                (Account::OnePassword, Verb::Record, "volume: data"),
            ],
            Some(free_data(80)),
            2,
        ),
        (
            "destroy",
            data_free,
            destroy_data(),
            vec![
                (
                    Account::Vultr,
                    Verb::Remove,
                    "volume: data (40 GB, performance)",
                ),
                (Account::OnePassword, Verb::Remove, "volume: data"),
            ],
            None,
            2,
        ),
    ];
    for (case, setup, action, expected, record, applies) in cases {
        let world = orchard_on_its_instance(World::over_vault());
        setup(&world);
        world.kill_a_volume_run_in_its_1password_write(KILLED_RUN, case);

        let again = world.volume(&action).unwrap();

        assert_eq!(rows(&again), expected, "{case}");
        assert_eq!(again.ending, Ending::Done, "{case}");
        assert_eq!(world.data_row().map(|r| r.record), record, "{case}");
        assert_eq!(world.volume_applies(), applies, "{case}");
        assert!(!world.work.join("volumes/data").exists(), "{case}");
    }
}

// The run the test above kills, in a process of its own; it is not a test of its own.
#[test]
#[ignore = "started, and killed, by the test above"]
fn the_volume_run_that_the_kill_test_starts() {
    World::run_volume_for_the_test_that_kills_it();
}

#[test]
fn a_run_whose_apply_fails_after_its_record_is_in_the_folder_is_finished_by_the_next_run() {
    let cases = [
        ("attach", attach_data_to("orchard"), data_on_orchard(40)),
        ("grow", grow_data(80), free_data(80)),
    ];
    for (case, action, record) in cases {
        let world = with_orchard();
        data_free(&world);
        world.set("volume-apply-fails", "");
        let failed = world.volume(&action).unwrap();
        world.unset("volume-apply-fails");

        let again = world.volume(&action).unwrap();

        assert_eq!(failed.ending, Ending::Failed, "{case}");
        assert_eq!(again.ending, Ending::Done, "{case}");
        assert_eq!(world.data_row().map(|r| r.record), Some(record), "{case}");
        assert_eq!(world.volume_applies(), 3, "{case}: the rerun applies again");
        assert!(!world.work.join("volumes/data").exists(), "{case}");
    }
}

#[test]
fn a_storage_new_run_again_with_other_arguments_than_its_leftover_is_refused() {
    let in_ewr = |world: &World| {
        let mut settings = support::settings();
        settings.defaults.region = "ewr".to_owned().try_into().unwrap();
        world.store().save_settings(&settings).unwrap();
    };
    let cases = [
        ("other size", new_data(50), None),
        (
            "other kind",
            VolumeAction::New {
                name: VolumeName::try_from("data".to_owned()).unwrap(),
                size_gb: 40,
                kind: VolumeKind::Standard,
                region: None,
            },
            None,
        ),
        ("other region", new_data(40), Some(in_ewr)),
    ];
    for (case, again, change) in cases {
        let world = with_orchard().refusing_writes("1Password is unreachable");
        world.volume(&new_data(40)).unwrap();
        world.mend();
        if let Some(change) = change {
            change(&world);
        }

        let refused = world
            .engine()
            .plan_volume(&again)
            .map(|_| ())
            .map_err(|e| e.message);

        assert_eq!(
            refused,
            Err("an earlier storage new made volume data with 40 GB, performance, in sgp: run it again with those to finish it".to_owned()),
            "{case}"
        );
    }
}

#[test]
fn a_volume_run_whose_plan_is_no_longer_the_one_shown_or_that_is_stopped_applies_nothing() {
    let stale = Err("the plan changed since it was shown: run the same command again".to_owned());
    let running = Err("an OpenTofu run for volume data from an earlier drydock is still going on: wait for it to end, then run this again".to_owned());
    let grown_since = |world: &World| -> Option<std::fs::File> {
        world.volume(&grow_data(60)).unwrap();
        None
    };
    let tofu_at_work = |world: &World| {
        let folder = world.work.join("volumes/data");
        std::fs::create_dir_all(&folder).unwrap();
        let out = std::fs::File::create(folder.join("terraform.tfout")).unwrap();
        out.lock().unwrap();
        Some(out)
    };
    let cases = [
        (
            "the volume grown since the plan was shown",
            grown_since as fn(&World) -> _,
            false,
            stale,
        ),
        (
            "an OpenTofu still at work on the volume",
            tofu_at_work,
            false,
            running,
        ),
        (
            "stopped before its first row",
            |_| None,
            true,
            Ok(Ending::Stopped),
        ),
    ];
    for (case, between, stop, expected) in cases {
        let world = with_orchard();
        data_free(&world);
        let plan = world.engine().plan_volume(&grow_data(80)).unwrap();
        let _held = between(&world);
        let applies = world.volume_applies();

        let ended = world
            .engine()
            .run_volume(&grow_data(80), &plan, &mut |_| (), &|| stop)
            .map_err(|e| e.message);

        assert_eq!(ended, expected, "{case}");
        assert_eq!(world.volume_applies(), applies, "{case}");
    }
}

// `data` naming orchard by its name, on a machine orchard had before.
fn data_named_for_orchard_on_an_older_machine(world: &World) {
    data_attached(world);
    let row = world.data_row().unwrap();
    let record = VolumeFile {
        instance: Some("inst-older".to_owned().try_into().unwrap()),
        ..row.record
    };
    let write = VolumeWrite {
        volume: VolumeName::try_from("data".to_owned()).unwrap(),
        record,
        state: row.state,
    };
    world.store().write_volume(write).unwrap();
}

// The volume a destroy releases, waits for and records is the one on orchard's machine, as its
// item or its folder's newer state shows it; the server's name in an item binds nothing.
#[test]
fn a_destroy_binds_the_volume_on_the_servers_machine_by_its_instance() {
    let cases = [
        (
            "recorded with the server's name",
            data_attached as fn(&World),
            true,
        ),
        (
            "recorded by its instance alone",
            |world: &World| data_moved_to(world, "inst-orchard"),
            true,
        ),
        (
            "attached in a newer state in the folder",
            data_attached_in_the_folder_alone,
            true,
        ),
        (
            "named for the server on another machine",
            data_named_for_orchard_on_an_older_machine,
            false,
        ),
    ];
    for (case, setup, bound) in cases {
        let world = with_orchard().ready_to_destroy();
        setup(&world);

        let plan = world
            .engine()
            .plan(&Action::Destroy {
                name: orchard_name(),
                purge: true,
            })
            .unwrap();

        let volume_rows: Vec<_> = plan
            .steps
            .iter()
            .filter(|s| s.target.starts_with("volume: ") && !s.is_left_behind())
            .map(|s| (s.account, s.verb))
            .collect();
        let expected = match bound {
            true => vec![
                (Account::Server, Verb::Release),
                (Account::Vultr, Verb::Wait),
                (Account::OnePassword, Verb::Record),
                (Account::Vultr, Verb::Remove),
                (Account::OnePassword, Verb::Remove),
            ],
            false => vec![],
        };
        assert_eq!(volume_rows, expected, "{case}");
    }
}
