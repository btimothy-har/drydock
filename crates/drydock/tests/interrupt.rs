//! The gate between a Ctrl-C and the end of the plan.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use drydock::commands::interrupt::{Planning, stop_the_plan};
use drydock_core::process::Cancel;

// A Ctrl-C that found the plan being made and is still cancelling when the plan ends must
// land before the run begins: a cancel after it would stay on the runner of the run and kill
// the programs of the apply.
#[test]
fn a_cancel_that_began_while_the_plan_was_made_lands_before_the_plan_is_over() {
    let planning = Planning::new();
    planning.set(true);
    let landed = AtomicBool::new(false);
    let (inside, entered) = mpsc::channel();

    thread::scope(|scope| {
        scope.spawn(|| {
            planning.interrupt(|| {
                inside.send(()).unwrap();
                thread::sleep(Duration::from_millis(300));
                landed.store(true, Ordering::SeqCst);
            });
        });
        entered.recv().unwrap();

        planning.set(false);

        assert!(landed.load(Ordering::SeqCst));
    });
}

#[test]
fn a_ctrl_c_after_the_plan_is_over_cancels_nothing() {
    let planning = Planning::new();
    planning.set(true);
    planning.set(false);

    let stopped = planning.interrupt(|| panic!("the plan was over"));

    assert!(!stopped);
}

// A cancel that panicked must not turn every later call on the flag into a panic: the main thread
// ends the plan with it.
#[test]
fn a_cancel_that_panicked_leaves_the_planning_flag_usable() {
    let planning = Planning::new();
    planning.set(true);
    let panicked = thread::scope(|scope| {
        scope
            .spawn(|| planning.interrupt(|| panic!("the cancel failed")))
            .join()
    });
    assert!(panicked.is_err());

    planning.set(false);

    assert!(!planning.interrupt(|| panic!("the plan was over")));
}

// A print can stall (a full pipe) and must not hold the cancel back.
#[test]
fn a_ctrl_c_in_the_plan_cancels_before_it_prints() {
    let cancel = Cancel::new();
    let mut cancelled_when_said = None;

    stop_the_plan(&cancel, |_| {
        cancelled_when_said = Some(cancel.is_cancelled());
    });

    assert_eq!(cancelled_when_said, Some(true));
}
