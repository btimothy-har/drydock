//! The real `op` is the Mac runner's default, and no test rig ever resolves it.

mod common;

use std::ffi::OsString;

use common::mac_running;
use drydock_core::process::{Cmd, Program, Runner};

#[test]
fn the_mac_runner_starts_op_by_its_own_name_unless_its_variable_says_otherwise() {
    let plain = Runner::mac_with(|_| None);
    let overridden =
        Runner::mac_with(|name| (name == "DRYDOCK_OP").then(|| OsString::from("/x/op")));

    assert_eq!(plain.program(Program::Op), "op");
    assert_eq!(overridden.program(Program::Op), "/x/op");
}

// The rig points `op` at a path no file has, whether or not an `op` is on this machine's PATH.
#[test]
fn a_rig_runner_cannot_start_op_unless_the_test_gave_a_stand_in() {
    let runner = mac_running("DRYDOCK_TOFU", "/x/tofu".into());

    let run = runner.run(Cmd::new(Program::Op)).unwrap_err();
    let attached = runner.run_attached(Cmd::new(Program::Op)).unwrap_err();

    assert_ne!(runner.program(Program::Op), "op");

    assert_eq!(run.to_string(), "cannot run op");
    assert_eq!(attached.to_string(), "cannot run op");
}
