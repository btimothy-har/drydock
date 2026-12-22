//! A volume's actions as the engine plans and runs them over its own stack: the rows, the calls
//! of the stack, what 1Password holds after, what is refused and with what sentence, and a run
//! cut short and run again. Stand-ins for `tofu`, `ssh`, `curl` and, where a run is killed, `op`.

mod common;
mod engine_rig;
mod support;

use drydock::engine::event::Ending;
use drydock::engine::plan::{Account, Verb};
use drydock::engine::{Action, VolumeAction};
use drydock::model::VolumeFile;
use drydock_core::types::{VolumeKind, VolumeName};
use engine_rig::volume::{
    VolumeRan, attach_data_to, destroy_data, grow_data, new_data, orchard_on_its_instance,
    with_orchard,
};
use engine_rig::{World, orchard_name, what_failed};

const KILLED_RUN: &str = "the_volume_run_that_the_kill_test_starts";

fn rows(ran: &VolumeRan) -> Vec<(Account, Verb, &str)> {
    ran.plan
        .steps
        .iter()
        .map(|s| (s.account, s.verb, s.target.as_str()))
        .collect()
}

// The volume `data` as `storage new data <size_gb>` makes it: free, in the default region.
fn free_data(size_gb: u32) -> VolumeFile {
    VolumeFile {
        region: "sgp".to_owned().try_into().unwrap(),
        size_gb,
        kind: VolumeKind::Performance,
        mount_id: "sgp-0123456789abcd".to_owned().try_into().unwrap(),
        instance: None,
        server: None,
    }
}

fn data_on_orchard(size_gb: u32) -> VolumeFile {
    VolumeFile {
        instance: Some("inst-orchard".to_owned().try_into().unwrap()),
        server: Some(orchard_name()),
        ..free_data(size_gb)
    }
}

// `data` on an instance no server of drydock's has, as Vultr's console leaves it.
fn data_on_grove(size_gb: u32) -> VolumeFile {
    VolumeFile {
        instance: Some("inst-grove".to_owned().try_into().unwrap()),
        ..free_data(size_gb)
    }
}

// The worlds a test starts from, orchard made on `inst-orchard` in each.
fn no_volume(_: &World) {}

fn data_free(world: &World) {
    world.volume(&new_data(40)).unwrap();
}

fn data_attached(world: &World) {
    data_free(world);
    world.volume(&attach_data_to("orchard")).unwrap();
}

// `data` recorded on `instance` with no server's name: grown after the console attached it.
fn data_moved_to(world: &World, instance: &str) {
    data_free(world);
    world.set("attached-at-vultr", instance);
    world.volume(&grow_data(45)).unwrap();
    world.unset("attached-at-vultr");
}

fn data_moved_to_grove(world: &World) {
    data_moved_to(world, "inst-grove");
}

fn data_made_in_ewr(world: &World) {
    let mut settings = support::settings();
    settings.defaults.region = "ewr".to_owned().try_into().unwrap();
    world.store().save_settings(&settings).unwrap();
    data_free(world);
}
// `data` free, and a volume `logs` on orchard.
fn data_free_and_logs_on_orchard(world: &World) {
    let logs = VolumeName::try_from("logs".to_owned()).unwrap();
    world
        .volume(&VolumeAction::New {
            name: logs.clone(),
            size_gb: 10,
            kind: VolumeKind::Performance,
        })
        .unwrap();
    world
        .volume(&VolumeAction::Attach {
            name: logs,
            server: orchard_name(),
        })
        .unwrap();
    data_free(world);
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
            ],
            data_on_orchard(80),
            grow.clone(),
        ),
        (
            "grow to the same size",
            data_free,
            None,
            grow_data(40),
            vec![],
            free_data(40),
            vec![],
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
        (
            "removed at Vultr already",
            data_free,
            Some("vultr-lost-it"),
            vec!["init", "apply -refresh-only"],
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

#[test]
fn an_attach_vultr_already_made_to_the_server_is_recorded_without_an_apply() {
    let world = with_orchard();
    data_free(&world);
    world.set("attached-at-vultr", "inst-orchard");

    let ran = world.volume(&attach_data_to("orchard")).unwrap();

    assert_eq!(ran.ending, Ending::Done);
    assert_eq!(world.volume_applies(), 1, "the new volume's apply only");
    assert_eq!(world.data_row().unwrap().record, data_on_orchard(40));
}

// Where a refusal comes: the plan, from 1Password and the folder alone, or the run, once Vultr
// was read.
#[derive(Debug, Clone, Copy, PartialEq)]
enum When {
    Plan,
    Run,
}

#[test]
fn an_action_that_would_lose_data_or_go_where_it_was_not_asked_is_refused_and_changes_nothing() {
    use When::{Plan, Run};
    let free =
        "volume data is attached to instance inst-grove: it is freed when that server is destroyed";
    let replace = "the plan would replace volume data and lose its data: drydock never does that";
    let create = "the plan would make a new volume data: only storage new makes one";
    let moved = "volume data changed at Vultr since it was read: its plan does more than attach it to orchard; nothing was applied: run this again";
    let unknown = "1Password holds no volume named data";
    let cases = [
        (
            "attach of a volume Vultr lists on another instance",
            data_free as fn(&World),
            Some(("attached-at-vultr", "inst-grove")),
            attach_data_to("orchard"),
            Run,
            free,
        ),
        (
            "attach of a volume recorded and listed on another instance",
            data_moved_to_grove,
            None,
            attach_data_to("orchard"),
            Run,
            free,
        ),
        (
            "destroy of an attached volume",
            data_attached,
            None,
            destroy_data(),
            Run,
            "volume data is attached to orchard: destroy that server first",
        ),
        (
            "destroy of a volume Vultr lists on an instance",
            data_free,
            Some(("attached-at-vultr", "inst-grove")),
            destroy_data(),
            Run,
            "volume data is attached to instance inst-grove: destroy that server first",
        ),
        (
            "grow by less than 5 GB",
            data_free,
            None,
            grow_data(44),
            Plan,
            "volume data is 40 GB: a grow is at least 5 GB more (Vultr's rule), so 45 GB or more",
        ),
        (
            "grow to less than the volume's size",
            data_free,
            None,
            grow_data(30),
            Plan,
            "volume data is 40 GB: a grow is at least 5 GB more (Vultr's rule), so 45 GB or more",
        ),
        (
            "grow below the size Vultr lists",
            data_free,
            Some(("size-at-vultr", "100")),
            grow_data(60),
            Run,
            "volume data is 100 GB: a grow is at least 5 GB more (Vultr's rule), so 105 GB or more",
        ),
        (
            "grow whose plan changes nothing",
            data_free,
            Some(("plan-action", "no-op")),
            grow_data(80),
            Run,
            "the plan shows no change of volume data, not the update asked: nothing was applied",
        ),
        (
            "grow whose plan has an action not known here",
            data_free,
            Some(("plan-action", "forget")),
            grow_data(80),
            Run,
            "the plan for volume data is forget, not the update asked: nothing was applied",
        ),
        (
            "new whose plan replaces the volume",
            no_volume,
            Some(("plan-action", "replace")),
            new_data(40),
            Run,
            replace,
        ),
        (
            "grow whose plan replaces the volume",
            data_free,
            Some(("plan-action", "replace")),
            grow_data(80),
            Run,
            replace,
        ),
        (
            "grow whose plan deletes the volume",
            data_free,
            Some(("plan-action", "delete")),
            grow_data(80),
            Run,
            replace,
        ),
        (
            "destroy whose plan replaces the volume",
            data_free,
            Some(("plan-action", "replace")),
            destroy_data(),
            Run,
            replace,
        ),
        (
            "grow whose plan makes a volume",
            data_free,
            Some(("plan-action", "create")),
            grow_data(80),
            Run,
            create,
        ),
        (
            "attach whose plan makes a volume",
            data_free,
            Some(("plan-action", "create")),
            attach_data_to("orchard"),
            Run,
            create,
        ),
        (
            "destroy whose plan makes a volume",
            data_free,
            Some(("plan-action", "create")),
            destroy_data(),
            Run,
            create,
        ),
        (
            "attach whose own plan finds the volume attached since the refresh",
            data_free,
            Some(("attached-since-refresh", "inst-grove")),
            attach_data_to("orchard"),
            Run,
            moved,
        ),
        (
            "attach whose own plan attaches it elsewhere",
            data_free,
            Some(("plan-attaches-to", "inst-grove")),
            attach_data_to("orchard"),
            Run,
            moved,
        ),
        (
            "attach whose own plan also changes the volume",
            data_free,
            Some(("plan-changes-size", "")),
            attach_data_to("orchard"),
            Run,
            moved,
        ),
        (
            "destroy whose own plan finds the volume attached since the refresh",
            data_free,
            Some(("attached-since-refresh", "inst-grove")),
            destroy_data(),
            Run,
            "volume data is attached at Vultr since it was read: nothing was removed; destroy that server first",
        ),
        (
            "new of a volume 1Password holds",
            data_free,
            None,
            new_data(40),
            Plan,
            "volume data already exists: storage list shows it",
        ),
        (
            "grow of a volume 1Password does not hold",
            no_volume,
            None,
            grow_data(80),
            Plan,
            unknown,
        ),
        (
            "attach of a volume 1Password does not hold",
            no_volume,
            None,
            attach_data_to("orchard"),
            Plan,
            unknown,
        ),
        (
            "destroy of a volume 1Password does not hold",
            no_volume,
            None,
            destroy_data(),
            Plan,
            unknown,
        ),
        (
            "attach to a server drydock did not make",
            data_free,
            None,
            attach_data_to("grove"),
            Plan,
            "grove has no machine in 1Password: storage attach puts a volume on a server drydock made",
        ),
        (
            "attach to a server of another region",
            data_made_in_ewr,
            None,
            attach_data_to("orchard"),
            Plan,
            "volume data is in ewr and orchard in sgp: a volume attaches only to a server of its own region",
        ),
        (
            "grow of a volume Vultr no longer lists",
            data_free,
            Some(("vultr-lost-it", "")),
            grow_data(80),
            Run,
            "Vultr no longer lists the volume data (vol-1)",
        ),
        (
            "attach to a server that holds another volume",
            data_free_and_logs_on_orchard,
            None,
            attach_data_to("orchard"),
            Plan,
            "orchard already holds volume logs: one volume per server",
        ),
    ];
    for (case, setup, knob, action, when, sentence) in cases {
        let world = with_orchard();
        setup(&world);
        if let Some((knob, text)) = knob {
            world.set(knob, text);
        }
        let stored = world.data_row().map(|r| (r.record, r.state_serial));
        let calls = world.volume_calls().len();

        let refused = match world.engine().plan_volume(&action) {
            Err(e) => (Plan, e.message),
            Ok(plan) => {
                let mut events = Vec::new();
                let ending = world
                    .engine()
                    .run_volume(&action, &plan, &mut |e| events.push(e), &|| false)
                    .unwrap();
                assert_eq!(ending, Ending::Failed, "{case}");
                (Run, what_failed(&events))
            }
        };

        assert_eq!(refused, (when, sentence.to_owned()), "{case}");
        assert_eq!(
            world.data_row().map(|r| (r.record, r.state_serial)),
            stored,
            "{case}"
        );
        assert!(
            !world.work.join("volumes/data/record.json").exists(),
            "{case}"
        );
        let apply = world.volume_calls()[calls..].contains(&"apply".to_owned());
        assert!(!apply, "{case}");
        if when == Plan {
            assert_eq!(world.volume_calls().len(), calls, "{case}");
        }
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
            ],
            Some(data_on_orchard(40)),
            2,
        ),
        (
            "grow",
            data_free,
            grow_data(80),
            vec![left],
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
    let world = with_orchard().refusing_writes("1Password is unreachable");
    world.volume(&new_data(40)).unwrap();
    world.mend();

    let refused = world
        .engine()
        .plan_volume(&new_data(50))
        .map(|_| ())
        .map_err(|e| e.message);

    assert_eq!(
        refused,
        Err("an earlier storage new made volume data with 40 GB, performance, in sgp: run it again with those to finish it".to_owned())
    );
}

// `data` free in 1Password, and gone from the newer state a run left in the folder.
fn data_lost_in_the_folder_alone(world: &World) {
    data_free(world);
    let row = world.data_row().unwrap();
    let lineage = row.state.unwrap().lineage().to_owned();
    let folder = world.work.join("volumes/data");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("terraform.tfstate"),
        format!(
            r#"{{"serial":{},"lineage":"{lineage}","resources":[]}}"#,
            row.state_serial + 1
        ),
    )
    .unwrap();
}

// `data` free in 1Password, and attached to orchard in the newer state a run killed before its
// store left in the folder.
fn data_attached_in_the_folder_alone(world: &World) {
    data_free(world);
    let row = world.data_row().unwrap();
    let state = String::from_utf8(row.state.unwrap().bytes().to_vec())
        .unwrap()
        .replace(
            &format!("\"serial\":{}", row.state_serial),
            &format!("\"serial\":{}", row.state_serial + 1),
        )
        .replace(
            "\"attached_to\":{\"value\":\"\"}",
            "\"attached_to\":{\"value\":\"inst-orchard\"}",
        );
    let folder = world.work.join("volumes/data");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("terraform.tfstate"), state).unwrap();
}

#[test]
fn a_server_whose_instance_holds_a_volume_is_not_destroyed() {
    let cases = [
        (
            "recorded with the server's name",
            data_attached as fn(&World),
        ),
        ("recorded by its instance alone", |world: &World| {
            data_moved_to(world, "inst-orchard")
        }),
        (
            "attached in a newer state in the folder",
            data_attached_in_the_folder_alone,
        ),
    ];
    for (case, setup) in cases {
        let world = with_orchard();
        setup(&world);

        let refused = world
            .engine()
            .plan(&Action::Destroy {
                name: orchard_name(),
                purge: false,
            })
            .map(|_| ())
            .map_err(|e| e.message);

        assert_eq!(
            refused,
            Err("orchard holds volume data: drydock does not destroy a server that holds a volume yet".to_owned()),
            "{case}"
        );
    }
}
