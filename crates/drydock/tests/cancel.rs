//! Quitting while a worker is at work: a cancel ends the `op` read or the repeats of it, and
//! dropping the screen's workers kills what they run and waits for them.

mod common;

use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use common::{FakeOp, wait_until};
use drydock::screen::Workers;
use drydock_core::error::Result;
use drydock_core::process::{Cancel, Cmd, Program, Runner};

// What a stand-in that hangs writes beside itself: its pid, one line per start, in `runs`.
const HANGS: &str = "#!/bin/sh\nd=${0%/*}\necho $$ >>\"$d/runs\"\nexec sleep 30\n";

fn started(op: &FakeOp, runs: usize) {
    wait_until("the stand-in to start", || {
        op.recorded("runs")
            .is_some_and(|text| text.lines().count() >= runs)
    });
}

// Whether the process `pid` is gone.
fn gone(pid: &str) -> bool {
    !Command::new("sh")
        .args(["-c", &format!("kill -0 {pid} 2>/dev/null")])
        .status()
        .unwrap()
        .success()
}

#[test]
fn a_cancel_while_op_is_asked_kills_it_and_ends_the_read() {
    let op = FakeOp::new(&[("", "", 0)]);
    op.script("op", HANGS);
    let cancel = Cancel::new();
    let client = op.child().with_cancel(&cancel);
    let began = Instant::now();

    let error = thread::scope(|scope| {
        scope.spawn(|| {
            started(&op, 1);
            cancel.cancel();
        });
        client.operator_item(|_| {}).err().unwrap()
    });

    assert_eq!((error.code, error.message.as_str()), (1, "cancelled"));
    assert!(began.elapsed() < Duration::from_secs(5));
    assert_eq!(op.recorded("runs").unwrap().lines().count(), 1);
}

#[test]
fn a_cancel_between_the_repeats_of_a_call_ends_the_loop_and_starts_no_more() {
    let op = FakeOp::new(&[("", "", 0)]);
    op.script(
        "op",
        "#!/bin/sh\necho x >>\"${0%/*}/runs\"\necho '[ERROR] authorization timeout' >&2\nexit 1\n",
    );
    let cancel = Cancel::new();
    let client = op.child().with_cancel(&cancel);

    let error = client.operator_item(|_| cancel.cancel()).err().unwrap();

    assert_eq!((error.code, error.message.as_str()), (1, "cancelled"));
    assert_eq!(op.recorded("runs").unwrap().lines().count(), 1);
}

// A worker that runs the hanging stand-in and sends how the run ended.
fn hang(workers: &mut Workers, op: &FakeOp, sent: mpsc::Sender<Result<i32>>) {
    let path = op.path();
    workers.spawn(move |cancel| {
        let runner =
            Runner::mac_with(move |name| (name == "DRYDOCK_OP").then(|| path.clone().into()))
                .with_cancel(&cancel);
        let _ = sent.send(runner.run(Cmd::new(Program::Op)).map(|out| out.status));
    });
}

#[test]
fn dropping_the_workers_kills_what_each_runs_and_waits_for_every_one() {
    let op = FakeOp::new(&[("", "", 0)]);
    op.script("op", HANGS);
    let (sent, results) = mpsc::channel();
    let mut workers = Workers::new();
    hang(&mut workers, &op, sent.clone());
    hang(&mut workers, &op, sent);
    started(&op, 2);
    let began = Instant::now();

    drop(workers);

    assert!(began.elapsed() < Duration::from_secs(5));
    let ended: Vec<_> = results.try_iter().collect();
    assert_eq!(ended.len(), 2);
    for result in ended {
        assert_eq!(result.unwrap_err().message, "cancelled");
    }
    for pid in op.recorded("runs").unwrap().lines() {
        assert!(gone(pid), "{pid}");
    }
}
