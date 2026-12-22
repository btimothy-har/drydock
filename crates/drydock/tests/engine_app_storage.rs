//! What the server is told of the volume its machine holds: in the requests of an app action, in
//! the plan of a removal, and in the apply that follows a volume's attach or grow. Over the stand-in
//! vault and a stand-in `ssh` that is a server.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use app_rig::{Apps, app, held_app, remove_tally, tally};
use drydock::engine::event::Ending;
use engine_rig::orchard_name;
use serde_json::{Value, json};

const SERIAL: &str = "sgp-0123456789abcd";

fn storage_of(sent: &str) -> Value {
    serde_json::from_str::<Value>(sent).unwrap()["storage"].clone()
}

#[test]
fn an_app_action_sends_the_server_the_volume_its_own_machine_holds_and_no_other() {
    let held = json!({"volume": "pgdata", "serial": SERIAL});
    let cases = [
        (Some("i-1"), held),
        (Some("i-2"), Value::Null),
        (None, Value::Null),
    ];

    for (attached_to, expected) in cases {
        let apps = Apps::on_machine(|_| (), Some("i-1")).with_a_volume(attached_to);

        let ending = apps.add(&tally()).ending();

        assert_eq!(ending, Ending::Done, "{attached_to:?}");
        assert_eq!(storage_of(&apps.sent("plan")), expected, "{attached_to:?}");
        assert_eq!(storage_of(&apps.sent("apply")), expected, "{attached_to:?}");
    }
}

#[test]
fn removing_an_app_says_what_it_does_with_its_folder_and_a_purge_names_the_volume_it_deletes_on() {
    let deleted = (
        "user, home and data folder: tally",
        "Deleted: /data/tally on volume pgdata and all data in it",
    );
    let kept = ("app: tally", "Kept: /data/tally on volume pgdata");
    let with_serial = format!("tally {SERIAL}");
    // (the machine the volume is attached to, purge, the rows with a footnote, what follows
    // `drydock-server purge`)
    let cases = [
        (Some("i-1"), false, vec![kept], None),
        (Some("i-1"), true, vec![deleted], Some(with_serial.as_str())),
        (None, false, vec![], None),
        (None, true, vec![], Some("tally")),
    ];

    for (attached_to, purge, noted, purged) in cases {
        let apps = Apps::on_machine(
            |record| {
                record
                    .apps
                    .insert(app("tally"), held_app(18080, Some("tally"), true));
            },
            Some("i-1"),
        )
        .with_a_volume(attached_to);

        let went = apps.add(&remove_tally(purge));

        let case = format!("{attached_to:?} purge {purge}");
        assert_eq!(went.ending(), Ending::Done, "{case}");
        let footnoted: Vec<(&str, &str)> = (went.plan.steps.iter())
            .filter_map(|s| Some((s.target.as_str(), s.footnote.as_deref()?)))
            .collect();
        assert_eq!(footnoted, noted, "{case}");
        let arguments = apps.every_argument();
        let sent = arguments
            .lines()
            .find_map(|line| line.split_once("drydock-server purge "))
            .map(|(_, rest)| rest);
        assert_eq!(sent, purged, "{case}");
    }
}

#[test]
fn the_apply_after_an_attach_fails_unless_the_server_says_it_mounted_the_volume() {
    let mounted = r#"{"version":1,"steps":[{"step":"storage-mount","did":"created"}],"notes":["a note"],"failed":null}"#;
    let silent = r#"{"version":1,"steps":[{"step":"user","app":"tally","did":"unchanged"}],"notes":[],"failed":null}"#;
    let refused = r#"{"version":1,"steps":[],"notes":[],"failed":{"step":"storage-format","app":null,"message":"storage: the disk holds a gpt table"}}"#;
    let cases = [
        (mounted, Ok(()), vec!["a note"]),
        (
            silent,
            Err(
                "orchard did not say volume pgdata is mounted: its answer has no storage-mount step",
            ),
            vec![],
        ),
        (refused, Err("storage: the disk holds a gpt table"), vec![]),
    ];

    for (outcome, expected, said) in cases {
        let apps = Apps::on_machine(|_| (), Some("i-1")).with_a_volume(Some("i-1"));
        apps.apply_says(outcome);
        let mut notes = Vec::new();

        let result = apps
            .engine()
            .mount_volume(&orchard_name(), "i-1", &mut notes);

        assert_eq!(
            result.map_err(|e| e.message),
            expected.map_err(str::to_owned)
        );
        assert_eq!(notes, said);
    }
}

#[test]
fn the_apply_after_a_grow_carries_the_volume_and_needs_no_mount_in_the_answer() {
    let apps = Apps::on_machine(|_| (), Some("i-1")).with_a_volume(Some("i-1"));
    apps.apply_says(r#"{"version":1,"steps":[{"step":"storage-grow","did":"changed"}],"notes":[],"failed":null}"#);

    let result = apps
        .engine()
        .grow_volume(&orchard_name(), "i-1", &mut Vec::new());

    assert!(result.is_ok());
    assert_eq!(
        storage_of(&apps.sent("apply")),
        json!({"volume": "pgdata", "serial": SERIAL})
    );
}

#[test]
fn the_apply_after_an_attach_is_refused_when_no_volume_is_recorded_for_the_machine() {
    let apps = Apps::on_machine(|_| (), Some("i-1")).with_a_volume(Some("i-2"));

    let result = apps
        .engine()
        .mount_volume(&orchard_name(), "i-1", &mut Vec::new());

    assert_eq!(
        result.unwrap_err().message,
        "no volume is recorded as attached to orchard"
    );
    assert!(apps.calls().iter().all(|call| call != "ssh apply"));
}
