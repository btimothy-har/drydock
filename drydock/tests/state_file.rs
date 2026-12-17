//! OpenTofu's plain state as the store carries it.

use drydock::store::StateFile;

const STATE: &str = r#"{"version":4,"serial":7,"lineage":"a1b2","outputs":{},"resources":[{"key":"SECRET-VALUE"}]}"#;

#[test]
fn a_state_keeps_its_bytes_and_tells_its_serial_and_lineage() {
    let state = StateFile::parse(STATE.as_bytes().to_vec()).unwrap();

    assert_eq!(state.bytes(), STATE.as_bytes());
    assert_eq!((state.serial(), state.lineage()), (7, "a1b2"));
}

#[test]
fn text_that_is_no_state_is_refused_and_no_part_of_it_is_printed() {
    let rows = [
        ("not json", "key=SECRET-VALUE"),
        ("no serial", r#"{"lineage":"a","k":"SECRET-VALUE"}"#),
        ("no lineage", r#"{"serial":1,"k":"SECRET-VALUE"}"#),
        (
            "a serial that is text",
            r#"{"serial":"SECRET-VALUE","lineage":"a"}"#,
        ),
        ("a negative serial", r#"{"serial":-1,"lineage":"a"}"#),
    ];
    for (case, text) in rows {
        let error = StateFile::parse(text.as_bytes().to_vec()).unwrap_err();

        assert!(!error.message.contains("SECRET-VALUE"), "{case}: {error}");
    }
}

#[test]
fn a_state_prints_its_marks_and_never_its_bytes() {
    let state = StateFile::parse(STATE.as_bytes().to_vec()).unwrap();

    assert_eq!(format!("{state:?}"), "StateFile(serial 7, lineage a1b2)");
}
