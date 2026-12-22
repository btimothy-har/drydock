//! The plain state of one server: what is read from it and what never leaves it.

use drydock::store::StateFile;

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
