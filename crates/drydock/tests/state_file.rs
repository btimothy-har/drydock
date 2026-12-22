//! The plain state of one server or volume: what is read from it and what never leaves it.

use drydock::store::StateFile;
use serde_json::{Value, json};

#[test]
fn a_state_keeps_its_text_and_gives_its_serial_and_lineage() {
    let text = "{\n  \"serial\": 12,\n  \"lineage\": \"3f2a\",\n  \"outputs\": {}\n}";

    let state = StateFile::parse(text.as_bytes().to_vec()).unwrap();

    assert_eq!(state.bytes(), text.as_bytes());
    assert_eq!((state.serial(), state.lineage()), (12, "3f2a"));
}

#[test]
fn the_state_of_a_volume_gives_its_marks_and_is_not_taken_for_a_machine() {
    let text = include_str!("fixtures/volume-state.json");

    let state = StateFile::parse(text.as_bytes().to_vec()).unwrap();

    assert_eq!(
        (state.serial(), state.lineage()),
        (4, "0d9c53a8-3b6b-4a67-a1d2-5f3a6a8e9c11")
    );
    assert!(!state.holds_the_machine() && !state.holds_no_resources());
}

#[test]
fn text_that_is_not_a_state_is_refused_and_the_error_repeats_none_of_it() {
    let rows: [(&str, &[u8]); 5] = [
        ("not json", b"hunter2 is a password"),
        ("no serial", br#"{"lineage": "hunter2"}"#),
        (
            "a serial that is text",
            br#"{"serial": "hunter2", "lineage": "a"}"#,
        ),
        ("no lineage", br#"{"serial": 1, "hunter2": 1}"#),
        (
            "not utf-8",
            b"{\"serial\": 1, \"lineage\": \"\xff hunter2\"}",
        ),
    ];
    for (what, bytes) in rows {
        let refused = StateFile::parse(bytes.to_vec()).unwrap_err().to_string();

        assert!(!refused.contains("hunter2"), "{what}: {refused}");
        assert!(
            refused.contains("is not an OpenTofu state"),
            "{what}: {refused}"
        );
    }
}

#[test]
fn a_state_shows_its_marks_and_nothing_else_when_printed() {
    let state =
        StateFile::parse(br#"{"serial": 3, "lineage": "abc", "key": "hunter2"}"#.to_vec()).unwrap();

    assert_eq!(format!("{state:?}"), "StateFile(serial 3, lineage abc)");
}

fn volume_state(attached_to: &str) -> StateFile {
    let outputs = json!({
        "attached_to": {"value": attached_to, "type": "string"},
        "id": {"value": "00000000-0000-4000-8000-000000000001", "type": "string"},
        "mount_id": {"value": "sgp-0123456789abcd", "type": "string"},
        "size_gb": {"value": 40, "type": "number"},
        "region": {"value": "sgp", "type": "string"},
        "kind": {"value": "performance", "type": "string"}
    });
    let resources = json!([{
        "mode": "managed",
        "type": "vultr_block_storage",
        "instances": [{"attributes": {"id": "00000000-0000-4000-8000-000000000001"}}]
    }]);
    let text = json!({"serial": 1, "lineage": "a", "outputs": outputs, "resources": resources});
    StateFile::parse(text.to_string().into_bytes()).unwrap()
}

#[test]
fn a_volume_state_holds_the_volume_and_gives_its_outputs_with_a_free_volume_attached_to_none() {
    let rows = [("free", "", None), ("attached", "i-9f2", Some("i-9f2"))];
    for (case, attached_to, expected) in rows {
        let state = volume_state(attached_to);

        assert!(state.holds_the_volume(), "{case}");
        assert_eq!(
            state.output("id"),
            Some("00000000-0000-4000-8000-000000000001"),
            "{case}"
        );
        assert_eq!(
            state.output("mount_id"),
            Some("sgp-0123456789abcd"),
            "{case}"
        );
        assert_eq!(state.output("attached_to"), expected, "{case}");
        assert_eq!(state.output("size_gb"), Some("40"), "{case}");
        assert_eq!(state.output("region"), Some("sgp"), "{case}");
        assert_eq!(state.output("kind"), Some("performance"), "{case}");
    }
}

#[test]
fn a_state_without_a_managed_volume_that_has_an_instance_does_not_hold_the_volume() {
    let resource = |mode: &str, kind: &str, instances: Value| json!({"mode": mode, "type": kind, "instances": instances});
    let rows = [
        ("no resource", json!([])),
        (
            "a machine",
            json!([resource("managed", "vultr_instance", json!([{}]))]),
        ),
        (
            "a volume Vultr no longer lists",
            json!([resource("managed", "vultr_block_storage", json!([]))]),
        ),
        (
            "a volume only read",
            json!([resource("data", "vultr_block_storage", json!([{}]))]),
        ),
    ];
    for (case, resources) in rows {
        let text = json!({"serial": 1, "lineage": "a", "resources": resources}).to_string();

        let state = StateFile::parse(text.into_bytes()).unwrap();

        assert!(!state.holds_the_volume(), "{case}");
    }
}

#[test]
fn a_servers_instance_id_is_read_from_its_state_and_its_other_outputs_are_not() {
    let text = json!({
        "serial": 1,
        "lineage": "a",
        "outputs": {
            "instance_id": {"value": "i-9f2", "type": "string"},
            "tunnel_run_token": {"value": "hunter2", "type": "string", "sensitive": true}
        }
    })
    .to_string();

    let state = StateFile::parse(text.into_bytes()).unwrap();

    assert_eq!(state.output("instance_id"), Some("i-9f2"));
    assert_eq!(state.output("tunnel_run_token"), None);
}
