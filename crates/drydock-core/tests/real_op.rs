//! No test rig ever resolves the real `op`, nor the real `curl`.

mod common;

use common::mac_running;
use drydock_core::process::{Cmd, Program};

// The rig points `op` and `curl` at a path no file has, whether or not they are on this machine's
// PATH.
#[test]
fn a_rig_runner_cannot_start_op_or_curl_unless_the_test_gave_a_stand_in() {
    for (program, said) in [
        (Program::Op, "cannot run op"),
        (Program::Curl, "cannot run curl"),
    ] {
        let runner = mac_running("DRYDOCK_TOFU", "/x/tofu".into());

        let run = runner.run(Cmd::new(program)).unwrap_err();
        let attached = runner.run_attached(Cmd::new(program)).unwrap_err();

        assert_ne!(runner.program(program), program.name(), "{said}");
        assert_eq!(run.to_string(), said);
        assert_eq!(attached.to_string(), said);
    }
}
