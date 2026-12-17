//! Stopping a run: a cancel handle on the runner kills the child it is running and refuses the
//! runs after it; a run given a time to finish in kills a child that is still running at its end.

mod common;

use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use common::{Standins, gone, mac_running, wait_until};
use drydock_core::process::{Cancel, Cmd, Program};

// The pid a hanging stand-in wrote down, once it has.
fn started(dir: &Path) -> String {
    let mut pid = String::new();
    wait_until("the stand-in's pid", || {
        pid = std::fs::read_to_string(dir.join("pid")).unwrap_or_default();
        pid.ends_with('\n')
    });
    pid.trim_end().to_owned()
}

#[test]
fn a_run_after_a_cancel_does_not_start_its_program() {
    let cancel = Cancel::new();
    let runner = mac_running("DRYDOCK_OP", "/nonexistent/op".into()).with_cancel(&cancel);
    cancel.cancel();

    let error = runner.run(Cmd::new(Program::Op)).unwrap_err();

    assert_eq!((error.code, error.message.as_str()), (1, "cancelled"));
}

#[test]
fn a_held_program_ends_when_its_handle_is_dropped_a_cancelled_run_too() {
    let standins = Standins::new();
    let script = "#!/bin/sh\nd=${0%/*}\necho $$ >\"$d/pid\"\nexec sleep 30\n";
    let cancel = Cancel::new();
    let runner = mac_running("DRYDOCK_OP", standins.script("op", script)).with_cancel(&cancel);
    let held = runner.hold(Cmd::new(Program::Op)).unwrap();
    let pid = started(&standins.dir);
    cancel.cancel();

    drop(held);

    assert!(gone(&pid));
    assert_eq!(
        runner.hold(Cmd::new(Program::Op)).unwrap_err().message,
        "cancelled"
    );
}

#[test]
fn a_cancel_while_the_child_runs_kills_and_reaps_it_and_returns_nothing_it_printed() {
    let standins = Standins::new();
    let script = "#!/bin/sh\nd=${0%/*}\necho secret-output\necho $$ >\"$d/pid\"\nexec sleep 30\n";
    let cancel = Cancel::new();
    let runner = mac_running("DRYDOCK_OP", standins.script("op", script)).with_cancel(&cancel);
    let began = Instant::now();

    let (result, pid) = thread::scope(|scope| {
        let canceller = scope.spawn(|| {
            let pid = started(&standins.dir);
            cancel.cancel();
            pid
        });
        let result = runner.run(Cmd::new(Program::Op));
        (result, canceller.join().unwrap())
    });

    let error = result.unwrap_err();
    assert_eq!((error.code, error.message.as_str()), (1, "cancelled"));
    assert!(began.elapsed() < Duration::from_secs(5));
    assert!(gone(&pid));
}

#[test]
fn a_run_with_a_cancel_attached_returns_all_a_chatty_child_reads_and_writes() {
    let standins = Standins::new();
    let op = standins.script(
        "op",
        "#!/bin/sh\ncat\nhead -c 200000 /dev/zero >&2\nexit 3\n",
    );
    let runner = mac_running("DRYDOCK_OP", op).with_cancel(&Cancel::new());
    let input = vec![b'x'; 200_000];

    let output = runner
        .run(Cmd::new(Program::Op).stdin_bytes(input.clone()))
        .unwrap();

    assert_eq!(output.status, 3);
    assert_eq!(output.stdout, input);
    assert_eq!(output.stderr, vec![0; 200_000]);
}

#[test]
fn a_run_given_a_time_kills_and_reaps_the_child_still_running_at_its_end() {
    let standins = Standins::new();
    let script = "#!/bin/sh\nd=${0%/*}\necho $$ >\"$d/pid\"\nexec sleep 30\n";
    let runner = mac_running("DRYDOCK_OP", standins.script("op", script));
    let began = Instant::now();

    let error = runner
        .run(Cmd::new(Program::Op).within(Duration::from_millis(300)))
        .unwrap_err();

    assert_eq!(error.message, "did not finish in time");
    assert!(began.elapsed() < Duration::from_secs(5));
    assert!(gone(started(&standins.dir).as_str()));
}
