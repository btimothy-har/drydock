//! The state file on disk.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;

use common::Standins;
use drydock_core::state::State;

const STATE: &str = include_str!("fixtures/state.json");

fn names(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn a_saved_state_loads_back_equal_in_a_world_readable_file_with_no_temporary_beside_it() {
    let standins = Standins::new();
    let path = standins.dir.join("var/lib/drydock/state.json");
    let state = State::parse(STATE).unwrap();

    state.save(&path).unwrap();

    assert_eq!(State::load(&path).unwrap(), Some(state));
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o644
    );
    assert_eq!(names(path.parent().unwrap()), ["state.json"]);
}

#[test]
fn saving_over_a_damaged_state_file_replaces_it() {
    let standins = Standins::new();
    let path = standins.dir.join("state.json");
    fs::write(&path, "{ not json").unwrap();
    let state = State::parse(STATE).unwrap();

    state.save(&path).unwrap();

    assert_eq!(State::load(&path).unwrap(), Some(state));
}

#[test]
fn a_state_file_that_is_missing_loads_as_none() {
    let standins = Standins::new();

    assert_eq!(State::load(&standins.dir.join("state.json")).unwrap(), None);
}

#[test]
fn a_damaged_state_file_is_an_error_naming_the_path() {
    let rows = [
        ("not json", "{ not json"),
        ("a version nobody knows", r#"{"version":2}"#),
        ("no version", r#"{"apps":{}}"#),
    ];
    for (case, text) in rows {
        let standins = Standins::new();
        let path = standins.dir.join("state.json");
        fs::write(&path, text).unwrap();

        let error = State::load(&path).unwrap_err();

        assert!(
            error.message.starts_with(path.to_str().unwrap()),
            "{case}: {error}"
        );
    }
}

#[test]
fn a_state_with_no_vault_and_no_secrets_item_saves_and_loads_back_equal() {
    let standins = Standins::new();
    let path = standins.dir.join("state.json");
    let mut state = State::parse(STATE).unwrap();
    state.vault = None;
    state.apps.get_mut("alpha").unwrap().secrets_item = None;

    state.save(&path).unwrap();

    assert_eq!(State::load(&path).unwrap(), Some(state));
}

#[test]
fn a_state_with_a_key_drydock_does_not_know_is_refused_naming_the_path_and_the_key() {
    let standins = Standins::new();
    let path = standins.dir.join("state.json");
    let text = STATE.replace("\"vault\": \"srv-orchard\"", "\"stray\": 1");
    fs::write(&path, text).unwrap();

    let error = State::load(&path).unwrap_err();

    assert!(error.message.starts_with(path.to_str().unwrap()), "{error}");
    assert!(error.message.contains("`stray`"), "{error}");
    assert_eq!(error.code, 1);
}
