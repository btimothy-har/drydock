//! `storage new|attach|grow|destroy|list` as the plain command reads them and drives the engine:
//! what it accepts, what it prints and what it asks. Stand-ins for `tofu`, `ssh` and `curl`; the
//! store is in memory.

mod common;
mod engine_rig;
mod support;

use std::io::Cursor;

use common::runner_of;
use drydock::commands::server;
use drydock::commands::volume::{self, Storage};
use drydock::engine::VolumeAction;
use drydock_core::error::Error;
use drydock_core::types::{VolumeKind, VolumeName};
use engine_rig::World;
use engine_rig::volume::{attach_data_to, new_data, with_orchard};

const LIST: &str = "usage: drydock storage list";
const NEW: &str = "usage: drydock storage new <name> <GB> [--standard] [--region <region>] [--dry-run] [--yes] [--json]";
const GROW: &str = "usage: drydock storage grow <name> <GB> [--dry-run] [--yes] [--json]";
const EVERY: &str = "usage: drydock storage list\n       drydock storage new <name> <GB> [--standard] [--region <region>] [--dry-run] [--yes] [--json]\n       drydock storage attach <name> <server> [--dry-run] [--yes] [--json]\n       drydock storage grow <name> <GB> [--dry-run] [--yes] [--json]\n       drydock storage move <old> <new> [--dry-run] [--yes] [--json]\n       drydock storage destroy <name> [--dry-run] [--json]";

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

// What the command printed and returned for `line`, answered `input` on a terminal (none: no
// terminal).
fn run(world: &World, line: &str, input: Option<&str>) -> (String, Result<(), Error>) {
    let Storage::Change(request) = volume::parse(&words(line)).unwrap() else {
        panic!("{line} is not a change");
    };
    let mut out = Vec::new();
    let done = server::drive(
        &request,
        &runner_of(&[]),
        &world.engine(),
        input.is_some(),
        &mut Cursor::new(input.unwrap_or("")),
        &mut out,
    );
    (String::from_utf8(out).unwrap(), done)
}

#[test]
fn a_mistake_in_the_command_line_is_a_usage_error() {
    let rows = [
        ("", EVERY),
        ("new data", NEW),
        ("list --json", LIST),
        ("grow data 80 --standard", GROW),
        ("new data 0", "the size is a whole number of GB, not \"0\""),
        (
            "new data 4.5",
            "the size is a whole number of GB, not \"4.5\"",
        ),
        ("new data 40 --size 2", "unknown option --size"),
    ];
    for (line, message) in rows {
        assert_eq!(
            volume::parse(&words(line)),
            Err(Error::usage(message)),
            "{line}"
        );
    }
}

#[test]
fn a_new_volume_is_performance_unless_asked_standard() {
    let standard = VolumeAction::New {
        name: VolumeName::try_from("data".to_owned()).unwrap(),
        size_gb: 40,
        kind: VolumeKind::Standard,
        region: None,
    };

    assert!(matches!(
        volume::parse(&words("new data 40")),
        Ok(Storage::Change(r)) if r.action == new_data(40)
    ));
    assert!(matches!(
        volume::parse(&words("new data 40 --standard --yes")),
        Ok(Storage::Change(r)) if r.action == standard && r.yes
    ));
}

#[test]
fn a_move_takes_the_old_volume_and_then_the_new_one() {
    let wanted = VolumeAction::Move {
        name: VolumeName::try_from("data".to_owned()).unwrap(),
        to: VolumeName::try_from("bigger".to_owned()).unwrap(),
    };

    let read = volume::parse(&words("move data bigger --yes"));

    assert!(matches!(read, Ok(Storage::Change(r)) if r.action == wanted && r.yes));
}

#[test]
fn a_dry_run_prints_the_rows_and_writes_nothing() {
    let world = World::in_memory();

    let (text, done) = run(&world, "new data 40 --dry-run", None);

    assert_eq!(done, Ok(()));
    assert_eq!(
        text,
        "New volume data (40 GB, performance)\n\
         1. Vultr create volume: data (40 GB, performance)\n\
         2. 1Password record volume: data\n\
         Undo: drydock storage destroy data\n"
    );
    assert_eq!(world.recorded("volume-calls"), "");
    assert!(world.data_row().is_none());
}

#[test]
fn a_volume_is_destroyed_only_when_its_name_is_typed_on_a_terminal() {
    let rows = [
        (
            "--yes with no terminal",
            None,
            Err(Error::failure(
                "nothing was done: data is removed only when its name is typed on a terminal, and --yes does not stand in for it",
            )),
            false,
            true,
        ),
        ("another name typed", Some("dat\n"), Ok(()), true, true),
        ("its name typed", Some("data\n"), Ok(()), false, false),
    ];
    for (case, input, result, declined, kept) in rows {
        let world = World::in_memory();
        world.volume(&new_data(40)).unwrap();

        let (text, done) = run(&world, "destroy data --yes", input);

        assert_eq!(done, result, "{case}");
        assert_eq!(
            text.ends_with("Nothing was done.\n"),
            declined,
            "{case}: {text}"
        );
        assert_eq!(world.data_row().is_some(), kept, "{case}");
    }
}

#[test]
fn the_list_shows_each_volume_with_its_size_kind_and_server() {
    let world = with_orchard();
    let empty = {
        let mut out = Vec::new();
        volume::list(world.store(), &mut out).unwrap();
        String::from_utf8(out).unwrap()
    };
    world.volume(&new_data(40)).unwrap();
    world.volume(&attach_data_to("orchard")).unwrap();
    world
        .volume(&VolumeAction::New {
            name: VolumeName::try_from("logs".to_owned()).unwrap(),
            size_gb: 10,
            kind: VolumeKind::Standard,
            region: None,
        })
        .unwrap();
    // `logs` is grown after Vultr's console put it on an instance no server of drydock's has.
    world.set("attached-at-vultr", "inst-grove");
    world
        .volume(&VolumeAction::Grow {
            name: VolumeName::try_from("logs".to_owned()).unwrap(),
            size_gb: 15,
        })
        .unwrap();
    world
        .volume(&VolumeAction::New {
            name: VolumeName::try_from("scratch".to_owned()).unwrap(),
            size_gb: 100,
            kind: VolumeKind::Standard,
            region: None,
        })
        .unwrap();

    let mut out = Vec::new();
    volume::list(world.store(), &mut out).unwrap();

    assert_eq!(empty, "no volumes\n");
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "data        40 GB  performance  orchard\n\
         logs        15 GB  standard     instance inst-grove\n\
         scratch    100 GB  standard     free\n"
    );
}
