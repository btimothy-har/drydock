//! `server new --storage`: the volume's rows around the server's, what a run leaves in the
//! store and on the server, and what is refused before anything is made. Over the stand-ins of
//! `server new` and of the volume's stack; the store is in memory.

mod common;
mod engine_rig;
mod support;

use drydock::engine::Action;
use drydock::engine::VolumeAction;
use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::{Account, StorageChoice, Verb};
use drydock::model::VolumeFile;
use drydock::store::{VolumeRow, VolumeWrite, Want};
use drydock_core::types::{NonEmpty, ServerName, VendorWord, VolumeKind, VolumeName};
use engine_rig::volume::{
    attach_data_to, data, holding_data_on, new_data, with_half_made_orchard, with_orchard,
};
use engine_rig::{World, orchard_name};
use serde_json::json;

fn new_orchard(region: Option<&str>, storage: StorageChoice) -> Action {
    Action::New {
        name: orchard_name(),
        region: region.map(|r| VendorWord::try_from(r.to_owned()).unwrap()),
        size: None,
        storage: Some(storage),
        profiles: None,
        packages: None,
    }
}

fn forty_gb() -> StorageChoice {
    StorageChoice::New {
        size_gb: 40,
        kind: VolumeKind::Performance,
    }
}

fn named(name: &str) -> StorageChoice {
    StorageChoice::Existing(VolumeName::try_from(name.to_owned()).unwrap())
}

// What a server that does not mount the volume answers: the run ends at the mount.
const NO_MOUNT: &str = r#"{"version":1,"steps":[],"notes":[],"failed":null}"#;

/// A world whose machine, once made, has the id `inst-orchard`.
fn world_making_inst_orchard() -> World {
    let world = World::in_memory();
    world.set("instance-id", "inst-orchard");
    world
}

// A case of a refusal: what is in the world, what is asked, and what is said.
type Refusal = (&'static str, fn() -> World, Action, &'static str);

fn rows(world: &World, action: &Action) -> Vec<(Account, Verb, String)> {
    let plan = world.engine().plan(action).unwrap();
    plan.steps
        .into_iter()
        .map(|s| (s.account, s.verb, s.target))
        .collect()
}

fn row(account: Account, verb: Verb, target: &str) -> (Account, Verb, String) {
    (account, verb, target.to_owned())
}

fn volume_row(world: &World, name: &str) -> VolumeRow {
    let name = VolumeName::try_from(name.to_owned()).unwrap();
    world.item_of(&name).unwrap()
}

fn new_plum(storage: StorageChoice) -> Action {
    Action::New {
        name: ServerName::try_from("plum".to_owned()).unwrap(),
        region: None,
        size: None,
        storage: Some(storage),
        profiles: None,
        packages: None,
    }
}

// What a run told: the notes and the messages of the steps that failed.
fn said(events: &[Event]) -> String {
    let words: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            Event::Note { message } | Event::StepFailed { message, .. } => Some(message.as_str()),
            _ => None,
        })
        .collect();
    words.join("\n")
}

// The requests the server's program was sent, one a line.
fn server_requests(world: &World) -> Vec<serde_json::Value> {
    world
        .recorded("server-requests")
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn ssh_applies(world: &World) -> usize {
    server_requests(world).len()
}

/// A run stopped once the server's install has built: the server is made, the volume is not
/// attached.
fn stopped_after_the_install(world: &World, action: &Action) -> engine_rig::Ran {
    world.go_with(action, &|| {
        world.recorded("install-calls").contains("build")
    })
}

#[test]
fn a_new_volume_is_made_before_the_server_and_attached_and_mounted_after_its_install() {
    let world = world_making_inst_orchard();

    let shown = rows(&world, &new_orchard(None, forty_gb()));

    assert_eq!(
        shown,
        [
            row(
                Account::Vultr,
                Verb::Create,
                "volume: orchard-data (40 GB, performance)"
            ),
            row(Account::OnePassword, Verb::Record, "volume: orchard-data"),
            row(
                Account::Vultr,
                Verb::Create,
                "server: orchard (add 2, change 0, destroy 0)"
            ),
            row(Account::Tailscale, Verb::Wait, "orchard joins tailnet"),
            row(Account::Server, Verb::Check, "admin login"),
            row(Account::Server, Verb::Install, "drydock-server"),
            row(
                Account::Vultr,
                Verb::Change,
                "volume: orchard-data (attach to orchard)"
            ),
            row(Account::OnePassword, Verb::Record, "volume: orchard-data"),
            row(Account::Server, Verb::Mount, "volume: orchard-data"),
            row(
                Account::Server,
                Verb::Install,
                "toolchain: base · versions from 17 Dec"
            ),
            row(Account::OnePassword, Verb::Record, "server: orchard"),
        ]
    );
    assert_eq!((world.applies(), world.volume_calls().len()), (0, 0));
}

#[test]
fn a_free_volume_given_by_name_is_read_at_vultr_first_and_not_made() {
    let world = world_making_inst_orchard();
    world.volume(&new_data(40)).unwrap();

    let shown = rows(&world, &new_orchard(None, named("data")));

    assert_eq!(
        shown[..2],
        [
            row(Account::Vultr, Verb::Wait, "volume: data to be free"),
            row(Account::OnePassword, Verb::Record, "volume: data"),
        ]
    );
    assert_eq!(
        shown[6..],
        [
            row(
                Account::Vultr,
                Verb::Change,
                "volume: data (attach to orchard)"
            ),
            row(Account::OnePassword, Verb::Record, "volume: data"),
            row(Account::Server, Verb::Mount, "volume: data"),
            row(
                Account::Server,
                Verb::Install,
                "toolchain: base · versions from 17 Dec"
            ),
            row(Account::OnePassword, Verb::Record, "server: orchard"),
        ]
    );
}

#[test]
fn a_standard_volume_is_asked_for_as_standard() {
    let world = world_making_inst_orchard();
    let standard = StorageChoice::New {
        size_gb: 40,
        kind: VolumeKind::Standard,
    };

    let shown = rows(&world, &new_orchard(None, standard));

    assert_eq!(shown[0].2, "volume: orchard-data (40 GB, standard)");
}

#[test]
fn a_run_ends_with_the_volume_on_the_machine_and_mounted_by_the_server() {
    let cases = [
        ("a number", None, forty_gb(), "orchard-data"),
        (
            "a free volume's name",
            Some(new_data(40)),
            named("data"),
            "data",
        ),
    ];
    for (case, earlier, storage, volume) in cases {
        let world = world_making_inst_orchard();
        if let Some(earlier) = earlier {
            world.volume(&earlier).unwrap();
        }

        let ran = world.go_with(&new_orchard(None, storage), &|| false);

        assert_eq!(ran.ending, Ending::Done, "{case}: {}", said(&ran.events));
        let held = volume_row(&world, volume).record;
        let serial = held.mount_id;
        let on = (held.instance.map(|i| i.to_string()), held.server);
        assert_eq!(
            on,
            (Some("inst-orchard".to_owned()), Some(orchard_name())),
            "{case}"
        );
        let sent = server_requests(&world).pop().unwrap();
        assert_eq!(
            sent["storage"],
            json!({"volume": volume, "serial": serial}),
            "{case}"
        );
        assert_eq!(ssh_applies(&world), 1, "{case}");
    }
}

#[test]
fn a_volume_that_cannot_go_with_the_server_is_refused_before_anything_is_made() {
    let long = "a-server-with-a-long-name-xyz";
    let cases: [Refusal; 8] = [
        (
            "no volume by that name",
            World::in_memory,
            new_orchard(None, named("data")),
            "1Password holds no volume named data",
        ),
        (
            "a free volume in another region",
            || {
                let world = World::in_memory();
                world.vultr_lists();
                world.volume(&new_data(40)).unwrap();
                world
            },
            new_orchard(Some("ewr"), named("data")),
            "volume data is in sgp and orchard would be in ewr",
        ),
        (
            "a server name too long for a volume name",
            World::in_memory,
            Action::New {
                name: ServerName::try_from(long.to_owned()).unwrap(),
                region: None,
                size: None,
                storage: Some(forty_gb()),
                profiles: None,
                packages: None,
            },
            "a-server-with-a-long-name-xyz-data, which is not a volume name",
        ),
        (
            "the volume it would make is there with another size",
            || {
                let world = World::in_memory();
                let name = VolumeName::try_from("orchard-data".to_owned()).unwrap();
                let kind = VolumeKind::Performance;
                let twenty = engine_rig::volume::new_named(name, 20, kind);
                world.volume(&twenty).unwrap();
                world
            },
            new_orchard(None, forty_gb()),
            "volume orchard-data exists with 20 GB, performance, not 40 GB, performance",
        ),
        (
            "the server holds another volume",
            || {
                let world = with_half_made_orchard();
                world.volume(&new_data(40)).unwrap();
                world.volume(&attach_data_to("orchard")).unwrap();
                world
            },
            new_orchard(None, forty_gb()),
            "orchard holds volume data: a server holds one volume",
        ),
        (
            "the volume it would make is there with another kind",
            || {
                let world = World::in_memory();
                let name = VolumeName::try_from("orchard-data".to_owned()).unwrap();
                let forty = engine_rig::volume::new_named(name, 40, VolumeKind::Performance);
                world.volume(&forty).unwrap();
                world
            },
            new_orchard(
                None,
                StorageChoice::New {
                    size_gb: 40,
                    kind: VolumeKind::Standard,
                },
            ),
            "not 40 GB, standard",
        ),
        (
            "a free volume a killed attach left in its folder",
            || {
                let world = with_orchard();
                world.volume(&new_data(40)).unwrap();
                let world = world.refusing_writes("1Password is unreachable");
                world.volume(&attach_data_to("orchard")).unwrap();
                world.mend();
                world
            },
            new_plum(named("data")),
            "a state of volume data that a killed run left: run storage grow data 40 to store it",
        ),
        (
            "a volume a killed run left in its folder",
            || {
                let world = World::in_memory().refusing_writes("1Password is unreachable");
                let name = VolumeName::try_from("orchard-data".to_owned()).unwrap();
                world
                    .volume(&engine_rig::volume::new_named(
                        name,
                        40,
                        VolumeKind::Performance,
                    ))
                    .unwrap();
                world.mend();
                world
            },
            new_orchard(None, forty_gb()),
            "a state of volume orchard-data that a killed run left: run storage new orchard-data 40 to store it",
        ),
    ];
    for (case, world, action, said) in cases {
        let world = world();
        let refused = world.engine().plan(&action).unwrap_err();

        assert!(
            refused.message.contains(said),
            "{case}: {}",
            refused.message
        );
    }
}

#[test]
fn a_volume_vultr_still_shows_attached_ends_the_run_before_the_server_is_made() {
    let world = with_orchard();
    world.volume(&new_data(40)).unwrap();
    world.volume(&attach_data_to("orchard")).unwrap();
    world.set("attached-at-vultr", "inst-orchard");
    let applies = world.applies();

    let ran = world.go_with(&new_plum(named("data")), &|| false);

    assert_eq!(ran.ending, Ending::Failed);
    assert!(said(&ran.events).contains("Vultr still shows volume data attached"));
    assert!(
        !said(&ran.events).contains("is made and"),
        "no server was made"
    );
    assert_eq!(world.applies(), applies, "no machine was made");
}

// The store records `data` as attached to `server`, while Vultr shows it free.
fn data_recorded_attached_to(world: &World, server: &str) {
    world.volume(&new_data(40)).unwrap();
    let free = world.data_row().unwrap();
    let stale = VolumeFile {
        instance: Some(NonEmpty::try_from("inst-gone".to_owned()).unwrap()),
        server: Some(ServerName::try_from(server.to_owned()).unwrap()),
        ..free.record
    };
    let write = VolumeWrite {
        volume: data(),
        record: stale,
        state: free.state,
    };
    world.store().write_volume(write).unwrap();
}

#[test]
fn a_volume_recorded_attached_that_vultr_shows_free_is_taken() {
    let world = world_making_inst_orchard();
    data_recorded_attached_to(&world, "gone");

    let ran = world.go_with(&new_orchard(None, named("data")), &|| false);

    assert_eq!(ran.ending, Ending::Done, "{}", said(&ran.events));
    let held = world.data_row().unwrap().record;
    assert_eq!(held.server, Some(orchard_name()));
}

#[test]
fn a_volume_vultr_no_longer_lists_ends_the_run_before_the_server_is_made() {
    let world = world_making_inst_orchard();
    world.volume(&new_data(40)).unwrap();
    world.set("vultr-lost-it", "1");
    let applies = world.applies();

    let ran = world.go_with(&new_orchard(None, named("data")), &|| false);

    assert_eq!(ran.ending, Ending::Failed);
    assert!(said(&ran.events).contains("Vultr no longer has volume data"));
    assert_eq!(world.applies(), applies, "no machine was made");
}

#[test]
fn a_run_that_failed_at_the_mount_is_finished_by_running_it_again() {
    let world = world_making_inst_orchard();
    world.volume(&new_data(40)).unwrap();
    let action = new_orchard(None, named("data"));
    world.set("server-says", NO_MOUNT);
    let failed = world.go_with(&action, &|| false);
    world.unset("server-says");

    let again = world.go_with(&action, &|| false);

    assert_eq!(failed.ending, Ending::Failed);
    assert_eq!(again.ending, Ending::Done, "{}", said(&again.events));
    assert_eq!(ssh_applies(&world), 2, "the mount ran again");
}

#[test]
fn a_server_that_already_holds_its_volume_is_only_asked_to_mount_it_again() {
    let world = world_making_inst_orchard();
    let action = new_orchard(None, forty_gb());
    world.set("server-says", NO_MOUNT);
    world.go_with(&action, &|| false);

    let again = rows(&world, &action);

    let volume_rows: Vec<_> = again
        .iter()
        .filter(|(_, _, target)| target.starts_with("volume: "))
        .collect();
    assert_eq!(
        volume_rows,
        [&row(Account::Server, Verb::Mount, "volume: orchard-data")]
    );
}

#[test]
fn a_volume_that_still_names_a_machine_destroyed_earlier_does_not_count_as_held() {
    let world = holding_data_on(with_half_made_orchard());
    world.set("destroy-empties", "");
    world.set("attached-at-vultr", "inst-orchard");
    world.destroy();

    let shown = rows(&world, &new_orchard(None, forty_gb()));

    assert!(shown.contains(&row(
        Account::Vultr,
        Verb::Create,
        "volume: orchard-data (40 GB, performance)"
    )));
}

#[test]
fn the_volume_an_earlier_machine_of_the_server_left_is_taken_again_and_not_told_of() {
    let world = world_making_inst_orchard();
    data_recorded_attached_to(&world, "orchard");

    let ran = world.go_with(&new_orchard(None, named("data")), &|| false);

    assert_eq!(ran.ending, Ending::Done, "{}", said(&ran.events));
    assert!(!said(&ran.events).contains("earlier machine"));
}

#[test]
fn a_run_stopped_after_the_install_leaves_a_free_volume_and_runs_again_to_the_same_end() {
    let world = world_making_inst_orchard();
    let action = new_orchard(None, forty_gb());

    let stopped = stopped_after_the_install(&world, &action);
    let kept = volume_row(&world, "orchard-data").record;
    let again = world.go_with(&action, &|| false);

    assert_eq!(stopped.ending, Ending::Stopped);
    assert_eq!((kept.instance, kept.server), (None, None));
    assert_eq!(again.ending, Ending::Done, "{}", said(&again.events));
    let held = volume_row(&world, "orchard-data").record;
    assert_eq!(
        held.instance.map(|i| i.to_string()).as_deref(),
        Some("inst-orchard")
    );
    // One volume made and attached, one machine made, one mount.
    assert_eq!(
        (world.volume_applies(), world.applies(), ssh_applies(&world)),
        (2, 1, 1)
    );
}

#[test]
fn a_run_that_ends_before_the_volume_is_mounted_and_only_that_says_it_is_not_mounted() {
    let unmounted =
        "orchard is installed and volume data is not mounted on it: run the same command again";
    let cases = [
        ("stopped before the attach", None, true),
        (
            "a server that does not say it mounted",
            Some(("server-says", NO_MOUNT)),
            true,
        ),
        (
            "a toolchain switch that fails after the mount",
            Some(("toolchain-fails", "error: builder failed\n")),
            false,
        ),
    ];
    for (case, knob, says) in cases {
        let world = world_making_inst_orchard();
        world.volume(&new_data(40)).unwrap();
        if let Some((name, text)) = knob {
            world.set(name, text);
        }
        let action = new_orchard(None, named("data"));

        let ran = match knob {
            None => stopped_after_the_install(&world, &action),
            Some(_) => world.go_with(&action, &|| false),
        };

        assert_ne!(ran.ending, Ending::Done, "{case}");
        assert_eq!(
            said(&ran.events).contains(unmounted),
            says,
            "{case}: {}",
            said(&ran.events)
        );
    }
}

fn region_of(world: &World, volume: &str) -> String {
    let name = VolumeName::try_from(volume.to_owned()).unwrap();
    let snapshot = world.store().load(&Want::default()).unwrap();
    snapshot.volumes[&name].record.region.to_string()
}

#[test]
fn a_new_volume_made_with_a_server_is_made_in_the_servers_region_not_the_default() {
    let world = world_making_inst_orchard();
    world.vultr_lists();
    let action = new_orchard(Some("ewr"), forty_gb());
    let engine = world.engine();
    let plan = engine.plan(&action).unwrap();

    engine.run(&action, &plan, &mut |_| {}, &|| false).unwrap();

    assert_eq!(region_of(&world, "orchard-data"), "ewr");
}

#[test]
fn storage_new_makes_the_volume_in_the_region_given_and_else_in_the_settings_region() {
    for (asked, region) in [(None, "sgp"), (Some("ewr"), "ewr")] {
        let world = World::in_memory();
        world.vultr_lists();

        world.volume(&data_in(asked)).unwrap();

        assert_eq!(region_of(&world, "data"), region);
    }
}

#[test]
fn storage_new_in_a_region_vultr_does_not_have_is_refused_in_the_plan() {
    let world = World::in_memory();
    world.vultr_lists();

    let refused = world
        .engine()
        .plan_volume(&data_in(Some("xyz")))
        .unwrap_err();

    assert_eq!(refused.message, "Vultr has no region \"xyz\"");
}

fn data_in(region: Option<&str>) -> VolumeAction {
    VolumeAction::New {
        name: data(),
        size_gb: 40,
        kind: VolumeKind::Performance,
        region: region.map(|r| VendorWord::try_from(r.to_owned()).unwrap()),
    }
}
