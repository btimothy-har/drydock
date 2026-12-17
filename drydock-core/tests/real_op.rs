//! The Mac runner starts the real `op` only when a person opted in.

use std::ffi::OsString;

use drydock_core::process::{Cmd, Program, Runner};

fn runner_with_opt_in(value: Option<&'static str>) -> Runner {
    Runner::mac_with(move |name| {
        (name == "DRYDOCK_REAL_OP")
            .then_some(value)
            .flatten()
            .map(OsString::from)
    })
}

// The error is the runner's own: a started `op` would have answered with a status or
// "cannot run op".
#[test]
fn op_by_its_own_name_is_refused_without_the_exact_opt_in_and_started_by_no_call() {
    for value in [None, Some(""), Some("0"), Some("yes")] {
        let runner = runner_with_opt_in(value);
        let said = "the real op is not run without DRYDOCK_REAL_OP=1";

        let run = runner.run(Cmd::new(Program::Op)).unwrap_err();
        let attached = runner.run_attached(Cmd::new(Program::Op)).unwrap_err();

        assert_eq!(run.to_string(), said, "{value:?}");
        assert_eq!(attached.to_string(), said, "{value:?}");
    }
}
