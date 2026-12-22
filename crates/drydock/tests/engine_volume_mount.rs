//! What `storage attach` does after Vultr attached the volume: the server mounts it, and a run
//! that did not get that far is finished by the same command again. Over the stand-ins for
//! `tofu` and for a server that answers an apply.

mod common;
mod engine_rig;
mod support;

use drydock::engine::event::Ending;
use drydock::engine::plan::{Account, Verb};
use engine_rig::volume::{attach_data_to, new_data, with_orchard};
use engine_rig::{World, what_failed};
use serde_json::{Value, json};

fn free_data() -> World {
    let world = with_orchard();
    world.volume(&new_data(40)).unwrap();
    world
}

fn requests(world: &World) -> Vec<Value> {
    world
        .recorded("server-requests")
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn on_orchard(world: &World) -> bool {
    world
        .data_row()
        .and_then(|row| row.record.instance)
        .is_some_and(|instance| instance.as_str() == "inst-orchard")
}

#[test]
fn an_attach_ends_with_the_server_mounting_the_volume_the_record_now_holds() {
    let world = free_data();

    let ran = world.volume(&attach_data_to("orchard")).unwrap();

    assert_eq!(ran.ending, Ending::Done, "{}", what_failed(&ran.events));
    assert_eq!(
        ran.plan
            .steps
            .iter()
            .map(|s| (s.account, s.verb))
            .collect::<Vec<_>>(),
        [
            (Account::Vultr, Verb::Change),
            (Account::OnePassword, Verb::Record),
            (Account::Server, Verb::Mount),
        ]
    );
    let sent = requests(&world);
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0]["storage"],
        json!({"volume": "data", "serial": "sgp-0123456789abcd"})
    );
}

#[test]
fn a_mount_the_server_did_not_do_leaves_the_volume_attached_and_the_same_command_finds_it_so_and_mounts()
 {
    let silent = r#"{"version":1,"steps":[],"notes":[],"failed":null}"#;
    let cases = [
        (
            "a server that says nothing of the mount",
            "server-says",
            silent,
        ),
        ("a server that cannot be reached", "server-offline", ""),
    ];
    for (case, knob, text) in cases {
        let world = free_data();
        world.set(knob, text);

        let failed = world.volume(&attach_data_to("orchard")).unwrap();

        assert_eq!(failed.ending, Ending::Failed, "{case}");
        assert!(
            what_failed(&failed.events).ends_with(
                "volume data stays attached to orchard: run the same command again to mount it"
            ),
            "{case}: {}",
            what_failed(&failed.events)
        );
        assert!(on_orchard(&world), "{case}");

        world.unset(knob);
        let applies = world.volume_applies();
        let again = world.volume(&attach_data_to("orchard")).unwrap();

        assert_eq!(
            again.ending,
            Ending::Done,
            "{case}: {}",
            what_failed(&again.events)
        );
        assert_eq!(
            world.volume_applies(),
            applies,
            "{case}: Vultr is not asked again"
        );
        assert_eq!(requests(&world).len(), 2, "{case}");
    }
}

#[test]
fn a_record_of_the_volume_on_the_server_does_not_skip_the_attach_when_vultr_no_longer_has_it_there()
{
    let world = free_data();
    world.set("server-offline", "");
    world.volume(&attach_data_to("orchard")).unwrap();
    assert!(on_orchard(&world));
    world.unset("server-offline");
    world.set("attached-at-vultr", "");
    let applies = world.volume_applies();

    let again = world.volume(&attach_data_to("orchard")).unwrap();

    assert_eq!(again.ending, Ending::Done, "{}", what_failed(&again.events));
    assert_eq!(world.volume_applies(), applies + 1);
    assert_eq!(requests(&world).len(), 2);
}
