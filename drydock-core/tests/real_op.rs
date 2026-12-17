//! No test rig ever resolves the real `op`.

mod common;

use common::mac_running;
use drydock_core::process::{Cmd, Program};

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
