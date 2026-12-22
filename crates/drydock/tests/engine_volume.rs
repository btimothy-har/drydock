//! A volume's actions as the engine plans and runs them over its own stack: the rows, what
//! 1Password holds after, what is refused and with what sentence, and a run killed between Vultr
//! and 1Password run again. Stand-ins for `tofu`, `ssh` and `curl`; the store is in memory.

mod common;
mod engine_rig;
mod support;

use drydock::engine::Action;
use drydock::engine::event::Ending;
use drydock::engine::plan::{Account, Verb};
use drydock::model::VolumeFile;
use engine_rig::volume::{
    VolumeRan, attach_data_to, destroy_data, grow_data, new_data, with_orchard,
};
use engine_rig::{World, orchard_name, what_failed};

fn rows(ran: &VolumeRan) -> Vec<(Account, Verb, &str)> {
    ran.plan
        .steps
        .iter()
        .map(|s| (s.account, s.verb, s.target.as_str()))
        .collect()
}

// The volume `data` as `storage new data 40` makes it: free, in the default region.
fn free_data(size_gb: u32) -> VolumeFile {
    VolumeFile {
        region: "sgp".to_owned().try_into().unwrap(),
        size_gb,
        kind: drydock_core::types::VolumeKind::Performance,
        mount_id: "sgp-5a603325fbc646".to_owned().try_into().unwrap(),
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

// What refused the action: the plan's or the run's error, or the step that failed.
fn refusal(world: &World, action: &drydock::engine::VolumeAction) -> String {
    match world.volume(action) {
        Err(e) => e.message,
        Ok(ran) => what_failed(&ran.events),
    }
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
fn each_volume_action_does_its_rows_and_leaves_its_record_in_1password() {
    let world = with_orchard();
    let cases = [
        (
            "new",
            new_data(40),
            vec![
                (
                    Account::Vultr,
                    Verb::Create,
                    "volume: data (40 GB, performance)",
                ),
                (Account::OnePassword, Verb::Record, "volume: data"),
            ],
            Some(free_data(40)),
            vec!["init", "plan", "apply"],
        ),
        (
            "attach",
            attach_data_to("orchard"),
            vec![
                (
                    Account::Vultr,
                    Verb::Change,
                    "volume: data (attach to orchard)",
                ),
                (Account::OnePassword, Verb::Record, "volume: data"),
            ],
            Some(data_on_orchard(40)),
            vec![
                "init",
                "apply -refresh-only",
                "plan -var=attached_to=inst-orchard",
                "show",
                "apply",
            ],
        ),
        (
            "grow",
            grow_data(80),
            vec![
                (
                    Account::Vultr,
                    Verb::Change,
                    "volume: data (40 GB to 80 GB)",
                ),
                (Account::OnePassword, Verb::Record, "volume: data"),
            ],
            Some(data_on_orchard(80)),
            vec!["init", "apply -refresh-only", "plan", "apply"],
        ),
        (
            "grow to the same size",
            grow_data(80),
            vec![],
            Some(data_on_orchard(80)),
            vec![],
        ),
        (
            "grow by exactly 5 GB",
            grow_data(85),
            vec![
                (
                    Account::Vultr,
                    Verb::Change,
                    "volume: data (80 GB to 85 GB)",
                ),
                (Account::OnePassword, Verb::Record, "volume: data"),
            ],
            Some(data_on_orchard(85)),
            vec!["init", "apply -refresh-only", "plan", "apply"],
        ),
    ];
    for (case, action, expected, record, calls) in cases {
        let before = world.volume_calls().len();
        let ran = world.volume(&action).unwrap();

        assert_eq!(rows(&ran), expected, "{case}");
        assert_eq!(ran.ending, Ending::Done, "{case}");
        assert_eq!(world.data_row().map(|r| r.record), record, "{case}");
        assert_eq!(world.volume_calls()[before..], calls, "{case}");
    }
}

#[test]
fn a_free_volume_is_destroyed_at_vultr_and_forgotten() {
    let world = with_orchard();
    world.volume(&new_data(40)).unwrap();
    let before = world.volume_calls().len();

    let ran = world.volume(&destroy_data()).unwrap();

    assert_eq!(
        rows(&ran),
        [
            (
                Account::Vultr,
                Verb::Remove,
                "volume: data (40 GB, performance)"
            ),
            (Account::OnePassword, Verb::Remove, "volume: data"),
        ]
    );
    assert_eq!(ran.ending, Ending::Done);
    assert!(world.data_row().is_none());
    assert!(!world.work.join("volumes/data").exists());
    assert_eq!(
        world.volume_calls()[before..],
        [
            "init",
            "apply -refresh-only",
            "plan -destroy",
            "show",
            "apply"
        ]
    );
}

#[test]
fn an_attach_vultr_already_made_to_the_server_is_recorded_without_an_apply() {
    let world = with_orchard();
    world.volume(&new_data(40)).unwrap();
    world.set("attached-at-vultr", "inst-orchard");

    let ran = world.volume(&attach_data_to("orchard")).unwrap();

    assert_eq!(ran.ending, Ending::Done);
    assert_eq!(world.volume_applies(), 1, "the new volume's apply only");
    assert_eq!(world.data_row().unwrap().record, data_on_orchard(40));
}

// The worlds the refusals start from: orchard made on `inst-orchard`, and `data` as named.
fn no_volume(_: &World) {}

fn data_free(world: &World) {
    world.volume(&new_data(40)).unwrap();
}

fn data_on_orchard_now(world: &World) {
    data_free(world);
    world.volume(&attach_data_to("orchard")).unwrap();
}

fn data_made_in_ewr(world: &World) {
    let mut settings = support::settings();
    settings.defaults.region = "ewr".to_owned().try_into().unwrap();
    world.store().save_settings(&settings).unwrap();
    data_free(world);
}

#[test]
fn an_action_that_would_lose_data_or_go_where_it_was_not_asked_is_refused_before_any_apply() {
    let cases = [
        (
            "attach of a volume Vultr lists on another instance",
            data_free as fn(&World),
            Some(("attached-at-vultr", "inst-grove")),
            attach_data_to("orchard"),
            "volume data is attached to instance inst-grove: it is freed when that server is destroyed",
        ),
        (
            "destroy of an attached volume",
            data_on_orchard_now,
            None,
            destroy_data(),
            "volume data is attached to orchard: destroy that server first",
        ),
        (
            "destroy of a volume Vultr lists on an instance 1Password does not know",
            data_free,
            Some(("attached-at-vultr", "inst-grove")),
            destroy_data(),
            "volume data is attached to instance inst-grove: destroy that server first",
        ),
        (
            "grow by less than 5 GB",
            data_free,
            None,
            grow_data(44),
            "volume data is 40 GB: a grow is at least 5 GB more (Vultr's rule), so 45 GB or more",
        ),
        (
            "grow whose plan replaces the volume",
            data_free,
            Some(("plan-action", "replace")),
            grow_data(80),
            "the plan would replace volume data and lose its data: drydock never does that",
        ),
        (
            "grow whose plan makes a volume",
            data_free,
            Some(("plan-action", "create")),
            grow_data(80),
            "the plan would make a new volume data: only storage new makes one",
        ),
        (
            "attach whose plan makes a volume",
            data_free,
            Some(("plan-action", "create")),
            attach_data_to("orchard"),
            "the plan would make a new volume data: only storage new makes one",
        ),
        (
            "destroy whose plan makes a volume",
            data_free,
            Some(("plan-action", "create")),
            destroy_data(),
            "the plan would make a new volume data: only storage new makes one",
        ),
        (
            "attach whose own plan finds the volume attached since the refresh",
            data_free,
            Some(("attached-since-refresh", "inst-grove")),
            attach_data_to("orchard"),
            "volume data changed at Vultr since it was read: its plan does more than attach it to orchard; nothing was applied: run this again",
        ),
        (
            "destroy whose own plan finds the volume attached since the refresh",
            data_free,
            Some(("attached-since-refresh", "inst-grove")),
            destroy_data(),
            "volume data is attached at Vultr since it was read: nothing was removed; destroy that server first",
        ),
        (
            "new of a volume 1Password holds",
            data_free,
            None,
            new_data(40),
            "volume data already exists: storage list shows it",
        ),
        (
            "grow of a volume 1Password does not hold",
            no_volume,
            None,
            grow_data(80),
            "1Password holds no volume named data",
        ),
        (
            "attach of a volume 1Password does not hold",
            no_volume,
            None,
            attach_data_to("orchard"),
            "1Password holds no volume named data",
        ),
        (
            "destroy of a volume 1Password does not hold",
            no_volume,
            None,
            destroy_data(),
            "1Password holds no volume named data",
        ),
        (
            "attach to a server drydock did not make",
            data_free,
            None,
            attach_data_to("grove"),
            "grove has no machine in 1Password: storage attach puts a volume on a server drydock made",
        ),
        (
            "attach to a server of another region",
            data_made_in_ewr,
            None,
            attach_data_to("orchard"),
            "volume data is in ewr and orchard in sgp: a volume attaches only to a server of its own region",
        ),
        (
            "grow of a volume Vultr no longer lists",
            data_free,
            Some(("vultr-lost-it", "")),
            grow_data(80),
            "Vultr no longer lists the volume data (vol-1)",
        ),
    ];
    for (case, setup, knob, action, sentence) in cases {
        let world = with_orchard();
        setup(&world);
        let applies = world.volume_applies();
        if let Some((knob, text)) = knob {
            world.set(knob, text);
        }

        assert_eq!(refusal(&world, &action), sentence, "{case}");
        assert_eq!(world.volume_applies(), applies, "{case}");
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
fn a_run_killed_between_vultr_and_1password_run_again_ends_as_an_uninterrupted_one() {
    let cases = [
        ("new", vec![], new_data(40), Some(free_data(40)), 1),
        (
            "attach",
            vec![new_data(40)],
            attach_data_to("orchard"),
            Some(data_on_orchard(40)),
            2,
        ),
        (
            "grow",
            vec![new_data(40)],
            grow_data(80),
            Some(free_data(80)),
            2,
        ),
        ("destroy", vec![new_data(40)], destroy_data(), None, 2),
    ];
    for (case, before, action, record, applies) in cases {
        let world = with_orchard();
        for earlier in &before {
            world.volume(earlier).unwrap();
        }
        let world = world.refusing_writes("1Password is unreachable");
        let killed = world.volume(&action).unwrap();
        world.mend();

        let again = world.volume(&action).unwrap();

        assert_eq!(killed.ending, Ending::Failed, "{case}");
        assert_eq!(again.ending, Ending::Done, "{case}");
        assert_eq!(world.data_row().map(|r| r.record), record, "{case}");
        assert_eq!(world.volume_applies(), applies, "{case}");
        assert!(!world.work.join("volumes/data").exists(), "{case}");
    }
}

#[test]
fn a_server_that_holds_a_volume_is_not_destroyed() {
    let world = with_orchard();
    world.volume(&new_data(40)).unwrap();
    world.volume(&attach_data_to("orchard")).unwrap();

    let refused = world
        .engine()
        .plan(&Action::Destroy {
            name: orchard_name(),
            purge: false,
        })
        .unwrap_err();

    assert_eq!(
        refused.message,
        "orchard holds volume data: drydock does not destroy a server that holds a volume yet"
    );
    assert_eq!(
        world.data_row().unwrap().record.server,
        Some(orchard_name())
    );
}
