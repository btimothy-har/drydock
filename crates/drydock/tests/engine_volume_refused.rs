//! What a volume action refuses, where the refusal comes (the plan or the run) and with what
//! sentence, and that a refused action changes nothing. Stand-ins for `tofu`, `ssh` and `curl`.

mod common;
mod engine_rig;
mod support;

use drydock::engine::event::Ending;
use engine_rig::volume::*;
use engine_rig::{World, what_failed};

fn data_made_in_ewr(world: &World) {
    let mut settings = support::settings();
    settings.defaults.region = "ewr".to_owned().try_into().unwrap();
    world.store().save_settings(&settings).unwrap();
    data_free(world);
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
            "destroy of a volume recorded on orchard that Vultr lists on another instance",
            data_attached,
            Some(("attached-at-vultr", "inst-grove")),
            destroy_data(),
            Run,
            "volume data is attached to instance inst-grove: destroy that server first",
        ),
        (
            "destroy of a volume Vultr no longer lists",
            data_free,
            Some(("vultr-lost-it", "")),
            destroy_data(),
            Run,
            "Vultr no longer lists the volume data (vol-1)",
        ),
        (
            "grow by less than 5 GB",
            data_free,
            None,
            grow_data(44),
            Run,
            "volume data is 40 GB: a grow is at least 5 GB more (Vultr's rule), so 45 GB or more",
        ),
        (
            "grow to less than the volume's size",
            data_free,
            None,
            grow_data(30),
            Run,
            "volume data is 40 GB: a grow is at least 5 GB more (Vultr's rule), so 45 GB or more",
        ),
        (
            "grow whose own plan finds the volume grown since the refresh",
            data_free,
            Some(("size-since-refresh", "100")),
            grow_data(60),
            Run,
            "volume data changed at Vultr since it was read: its plan does more than grow it to 60 GB; nothing was applied: run this again",
        ),
        (
            "grow whose own plan also moves the volume",
            data_free,
            Some(("plan-attaches-to", "inst-grove")),
            grow_data(80),
            Run,
            "volume data changed at Vultr since it was read: its plan does more than grow it to 80 GB; nothing was applied: run this again",
        ),
        (
            "grow whose own plan grows to another size than asked",
            data_free,
            Some(("plan-changes-size", "")),
            grow_data(60),
            Run,
            "volume data changed at Vultr since it was read: its plan does more than grow it to 60 GB; nothing was applied: run this again",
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
            "the plan holds a change of a kind drydock does not know, `forget` of vultr_block_storage.volume: nothing was applied",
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
            "attach whose own plan also changes the volume's region",
            data_free,
            Some(("plan-changes", "region")),
            attach_data_to("orchard"),
            Run,
            moved,
        ),
        (
            "attach whose own plan also changes the volume's block type",
            data_free,
            Some(("plan-changes", "block_type")),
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
        (
            "attach to a server another volume's killed attach left on it",
            data_free_and_logs_on_orchard_in_the_folder_alone,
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
