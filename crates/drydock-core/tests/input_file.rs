//! A secret given to a child as a file at `INPUT_FILE`, through stand-in programs.

mod common;

use std::path::PathBuf;

use common::{RECORD, Standins, mac_running};
use drydock_core::error::Error;
use drydock_core::process::{Cmd, INPUT_FILE, Program, Runner, Secret};

fn token() -> Secret {
    Secret::token("s3cret-value.123".to_owned()).unwrap()
}

#[test]
fn a_secret_given_as_a_file_reaches_the_child_at_its_path_byte_for_byte_and_stdin_stays_empty() {
    let standins = Standins::new();
    let op = standins.script(
        "op",
        "#!/bin/sh\nd=${0%/*}\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done >\"$d/argv\"\ncat >\"$d/stdin\"\ncat \"$1\" >\"$d/file\"\n",
    );
    let state = "{\"serial\": 1}\n\n  no newline at the end";

    let cmd = Cmd::new(Program::Op)
        .arg(INPUT_FILE)
        .input_file(&Secret::text(state.to_owned()).unwrap());
    mac_running("DRYDOCK_OP", op).run(cmd).unwrap();

    assert_eq!(standins.recorded("file").unwrap(), state);
    assert_eq!(standins.recorded("stdin").unwrap(), "");
    assert_eq!(
        standins.recorded("argv").unwrap(),
        format!("{INPUT_FILE}\n")
    );
}

#[test]
fn the_server_runner_refuses_a_command_with_an_input_file() {
    let cmd = Cmd::new(Program::Op).input_file(&token());

    let refused = Runner::server().run(cmd).unwrap_err();

    assert_eq!(
        refused.to_string(),
        "an input file is only given on the Mac"
    );
}

#[test]
fn a_program_that_cannot_be_started_with_an_input_file_is_a_failure_naming_it() {
    let _standins = Standins::new();
    let runner = mac_running("DRYDOCK_OP", PathBuf::from("/nonexistent/drydock-test/op"));

    let refused = runner
        .run(Cmd::new(Program::Op).input_file(&token()))
        .unwrap_err();

    assert_eq!(refused, Error::failure("cannot run op"));
}

#[test]
fn a_held_program_is_refused_an_input_file_it_could_not_read() {
    let standins = Standins::new();
    let op = standins.script("op", RECORD);

    let refused = mac_running("DRYDOCK_OP", op)
        .hold(Cmd::new(Program::Op).input_file(&token()))
        .err()
        .unwrap();

    assert_eq!(refused.to_string(), "a held program takes no input file");
    assert_eq!(standins.recorded("argv"), None);
}
