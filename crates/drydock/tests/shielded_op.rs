//! A Ctrl-C reaches a process group as a whole. Once the runner is shielded it must not cut an
//! `op` call, a store write, and before that it takes `op` down with the rest of the group.

mod common;
mod support;

use std::fs;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::thread;

use common::wait_until;
use drydock_core::process::{Cmd, Program};
use signal_hook::consts::SIGINT;
use signal_hook::iterator::Signals;
use support::{Scratch, kill, mac_with};

// Stands still until the test lets it finish, as `op` does while a write is under way.
const STUCK_OP: &str = r#"#!/bin/sh
d=${0%/*}
: >"$d/started"
while [ ! -e "$d/go" ]; do sleep 0.05; done
"#;

// The run lives in a child of this test binary, in a process group of its own, so that the test
// can signal the group as a terminal does on Ctrl-C. It catches the signal as drydock does, and a
// handler does not survive the start of another program. Only that child, started by
// `a_ctrl_c_reaches_op_only_while_the_runner_is_not_shielded`, does anything here.
#[test]
fn the_run_child_of_the_ctrl_c_test() {
    let Ok(dir) = std::env::var("DRYDOCK_RUN_CHILD_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let mut signals = Signals::new([SIGINT]).unwrap();
    thread::spawn(move || signals.forever().for_each(drop));
    let runner = mac_with(vec![("DRYDOCK_OP", dir.join("op"))]);
    if std::env::var_os("DRYDOCK_RUN_CHILD_SHIELDED").is_some() {
        runner.shield();
    }

    let output = runner.run(Cmd::new(Program::Op)).unwrap();

    fs::write(dir.join("status"), output.status.to_string()).unwrap();
}

#[test]
fn a_ctrl_c_reaches_op_only_while_the_runner_is_not_shielded() {
    let rows = [(false, "-1"), (true, "0")];
    for (shielded, status) in rows {
        let scratch = Scratch::new();
        scratch.script("op", STUCK_OP);
        let mut run = Command::new(std::env::current_exe().unwrap());
        run.args(["--exact", "the_run_child_of_the_ctrl_c_test"])
            .env("DRYDOCK_RUN_CHILD_DIR", &scratch.0)
            .process_group(0)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if shielded {
            run.env("DRYDOCK_RUN_CHILD_SHIELDED", "1");
        }
        let mut child = run.spawn().unwrap();
        wait_until("op to be stuck", || scratch.path("started").exists());

        let sent = kill(&["-s", "INT", "--", &format!("-{}", child.id())]);
        fs::write(scratch.path("go"), "").unwrap();
        wait_until("the run to end", || !scratch.read("status").is_empty());
        child.wait().unwrap();

        assert!(sent, "shielded {shielded}");
        assert_eq!(scratch.read("status"), status, "shielded {shielded}");
    }
}
