//! What `storage grow` does after Vultr made the volume larger: the server grows the filesystem
//! when the volume is on a server's machine, and a run that did not get that far is finished by
//! the same command again. Over the stand-ins for `tofu` and for a server that answers an apply.

mod common;
mod engine_rig;
mod support;

use drydock::commands::server::plan_lines;
use drydock::engine::VolumeAction;
use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::{Account, Verb};
use engine_rig::volume::{attach_data_to, data, grow_data, new_data, with_orchard};
use engine_rig::{World, what_failed};
use serde_json::{Value, json};

fn requests(world: &World) -> Vec<Value> {
    world
        .recorded("server-requests")
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn attached_data() -> World {
    let world = with_orchard();
    world.volume(&new_data(40)).unwrap();
    world.volume(&attach_data_to("orchard")).unwrap();
    world
}

#[test]
fn a_grow_of_an_attached_volume_ends_with_the_server_growing_its_filesystem_and_a_free_one_has_no_server_row()
 {
    for (case, attached, rows, sent) in [
        (
            "attached",
            true,
            vec![
                (Account::Vultr, Verb::Change),
                (Account::OnePassword, Verb::Record),
                (Account::Server, Verb::Change),
            ],
            1,
        ),
        (
            "free",
            false,
            vec![
                (Account::Vultr, Verb::Change),
                (Account::OnePassword, Verb::Record),
            ],
            0,
        ),
    ] {
        let world = with_orchard();
        world.volume(&new_data(40)).unwrap();
        if attached {
            world.volume(&attach_data_to("orchard")).unwrap();
        }
        let before = requests(&world).len();

        let ran = world.volume(&grow_data(80)).unwrap();

        assert_eq!(
            ran.ending,
            Ending::Done,
            "{case}: {}",
            what_failed(&ran.events)
        );
        assert_eq!(
            ran.plan
                .steps
                .iter()
                .map(|s| (s.account, s.verb))
                .collect::<Vec<_>>(),
            rows,
            "{case}"
        );
        let sent_now = requests(&world);
        assert_eq!(sent_now.len() - before, sent, "{case}");
        if attached {
            assert_eq!(
                sent_now.last().unwrap()["storage"],
                json!({"volume": "data", "serial": "sgp-0123456789abcd"})
            );
        }
    }
}

#[test]
fn a_volume_recorded_attached_that_vultr_shows_free_leaves_the_server_row_nothing_to_do() {
    let world = attached_data();
    world.set("attached-at-vultr", "");
    let before = requests(&world).len();

    let ran = world.volume(&grow_data(80)).unwrap();

    assert_eq!(ran.ending, Ending::Done, "{}", what_failed(&ran.events));
    assert_eq!(requests(&world).len(), before);
    assert!(ran.events.iter().any(|e| matches!(
        e,
        Event::Output { line, .. } if line == "volume data is free at Vultr: the server has nothing to grow"
    )));
}

#[test]
fn a_filesystem_the_server_did_not_grow_leaves_the_volume_grown_and_the_same_command_does_it() {
    let silent = r#"{"version":1,"steps":[],"notes":[],"failed":null}"#;
    for (case, knob, text) in [
        (
            "a server that says nothing of the grow",
            "server-says",
            silent,
        ),
        ("a server that cannot be reached", "server-offline", ""),
    ] {
        let world = attached_data();
        world.set(knob, text);
        let before = requests(&world).len();

        let failed = world.volume(&grow_data(80)).unwrap();

        assert_eq!(failed.ending, Ending::Failed, "{case}");
        assert!(
            what_failed(&failed.events).ends_with(
                "volume data is grown: run the same command again to grow its filesystem"
            ),
            "{case}: {}",
            what_failed(&failed.events)
        );
        assert_eq!(world.data_row().unwrap().record.size_gb, 80, "{case}");

        world.unset(knob);
        let applies = world.volume_applies();
        let again = world.volume(&grow_data(80)).unwrap();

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
        assert_eq!(requests(&world).len() - before, 2, "{case}");
    }
}

// The plan of `action` as the plain command prints it, over a world of its own.
fn plan_text(attached: bool, action: VolumeAction) -> String {
    let world = with_orchard();
    world.volume(&new_data(40)).unwrap();
    if attached {
        world.volume(&attach_data_to("orchard")).unwrap();
    }
    plan_lines(&world.engine().plan_volume(&action).unwrap(), &data())
}

#[test]
fn the_server_rows_of_a_volumes_plan_name_the_server_and_not_the_volume() {
    let attach = plan_text(false, attach_data_to("orchard"));
    let grow = plan_text(true, grow_data(80));

    assert!(attach.contains("\n3. orchard mount volume: data\n"));
    assert!(grow.ends_with("\n3. orchard change volume: data"));
}
