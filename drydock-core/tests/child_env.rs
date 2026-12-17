//! What a child on the Mac does not inherit.

mod common;

use common::{Standins, mac_running};
use drydock_core::process::{Cmd, Program};

#[test]
fn a_child_on_the_mac_never_inherits_the_operator_item() {
    let standins = Standins::new();
    let script = "#!/bin/sh\necho \"${DRYDOCK_OPERATOR_FILE_KEY-unset}\" >\"${0%/*}/seen\"\n";
    let op = standins.script("op", script);
    // SAFETY: the only test of this binary, so no other thread reads the environment.
    unsafe { std::env::set_var("DRYDOCK_OPERATOR_FILE_KEY", "AGE-SECRET-KEY-1ABC") };

    mac_running("DRYDOCK_OP", op)
        .run(Cmd::new(Program::Op))
        .unwrap();

    assert_eq!(standins.recorded("seen").unwrap(), "unset\n");
}
