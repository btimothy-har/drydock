//! Where a child on the Mac stands against the terminal's Ctrl-C, before and after the runner
//! is shielded.

mod common;

use std::process::Command;

use common::{Standins, mac_running, wait_until};
use drydock_core::process::{Cmd, Program};

fn group_of(pid: &str) -> String {
    let ps = Command::new("ps")
        .args(["-o", "pgid=", "-p", pid])
        .output()
        .unwrap();
    String::from_utf8(ps.stdout).unwrap().trim().to_owned()
}

const SHOW_GROUP: &str = "#!/bin/sh\nps -o pgid= -p $$ >\"${0%/*}/seen\"\n";

#[test]
fn once_shielded_every_child_but_op_runs_in_a_group_of_its_own_and_before_that_none_does() {
    let rows = [
        ("DRYDOCK_TOFU", Program::Tofu, false, true),
        ("DRYDOCK_OP", Program::Op, true, true),
        ("DRYDOCK_TOFU", Program::Tofu, true, false),
        ("DRYDOCK_SSH", Program::Ssh, true, false),
        ("DRYDOCK_GIT", Program::Git, true, false),
    ];
    let drydocks = group_of(&std::process::id().to_string());
    assert!(!drydocks.is_empty());

    for (var, program, shielded, in_drydocks_group) in rows {
        let standins = Standins::new();
        let script = standins.script("child", SHOW_GROUP);
        let runner = mac_running(var, script);
        if shielded {
            runner.shield();
        }

        runner.run(Cmd::new(program)).unwrap();

        let child = standins.recorded("seen").unwrap().trim().to_owned();
        assert_eq!(child == drydocks, in_drydocks_group, "{var} shielded {shielded}");
    }
}

#[test]
fn a_held_child_is_shielded_like_a_run_one() {
    let standins = Standins::new();
    let agent = standins.script("agent", &format!("{SHOW_GROUP}exec sleep 30\n"));
    let runner = mac_running("DRYDOCK_SSH_AGENT", agent);
    runner.shield();

    let held = runner.hold(Cmd::new(Program::SshAgent)).unwrap();

    wait_until("the held child said its group", || {
        standins
            .recorded("seen")
            .is_some_and(|text| text.ends_with('\n'))
    });
    let child = standins.recorded("seen").unwrap().trim().to_owned();
    assert_ne!(child, group_of(&std::process::id().to_string()));
    drop(held);
}

#[test]
fn git_is_told_never_to_ask_on_the_terminal_only_once_shielded() {
    // A child not shielded sees what drydock itself was started with, which a person may have set.
    let ambient = std::env::var("GIT_TERMINAL_PROMPT").unwrap_or_default();
    for (shielded, seen) in [(false, format!("{ambient}\n")), (true, "0\n".to_owned())] {
        let standins = Standins::new();
        let git = standins.script(
            "git",
            "#!/bin/sh\necho \"$GIT_TERMINAL_PROMPT\" >\"${0%/*}/seen\"\n",
        );
        let runner = mac_running("DRYDOCK_GIT", git);
        if shielded {
            runner.shield();
        }

        runner.run(Cmd::new(Program::Git)).unwrap();

        assert_eq!(
            standins.recorded("seen").unwrap(),
            seen,
            "shielded {shielded}"
        );
    }
}
