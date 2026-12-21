//! The run page before its first step: the prepare row and the stop that ends the run before
//! anything is changed.

use drydock::engine::event::Ending;
use drydock::engine::plan::Step as PlanStep;
use drydock::screen::Step;
use drydock_core::types::ServerName;

use super::new_run::{
    ASKING_BAR, PREPARING_BAR, RUNNING_BAR, done, failed, finished, heard, prepared_page,
    preparing, running, started, with_orchard,
};
use super::new_server::{orchard_plan, planned};
use super::*;

const ASKING_BEFORE_BAR: &str = "Stop before the first step?   y stop   n or Esc go on";
const STOPPING_BEFORE_BAR: &str = "Stopping before the first step …   nothing has been changed";
const WAITING_BEFORE_BAR: &str = "Waiting for the preparation to finish: nothing has been changed";

#[test]
fn the_prepare_row_shows_from_the_yes_and_is_done_when_a_step_starts() {
    let table = [
        (
            "the yes, nothing said yet",
            vec![],
            "…",
            ["·", "·", "·", "·"],
            PREPARING_BAR,
        ),
        (
            "preparing",
            vec![preparing()],
            "…",
            ["·", "·", "·", "·"],
            PREPARING_BAR,
        ),
        (
            "the first step started",
            vec![preparing(), started(0)],
            "✓",
            ["…", "·", "·", "·"],
            RUNNING_BAR,
        ),
    ];
    for (case, events, prepare, marks, bar) in table {
        let mut screen = running();
        heard(&mut screen, events);

        assert_eq!(
            text(&screen),
            prepared_page("running", Some(prepare), marks, &[], bar),
            "{case}"
        );
    }
}

#[test]
fn the_help_says_the_host_key_is_learned_only_when_the_login_row_learns_it() {
    let mut known = orchard_plan();
    known.steps[2].target = "admin login, host key already on record".to_owned();
    let mut screen = planned(known);

    screen.key(press('?'));

    assert!(!text(&screen).contains("host key"));
}

#[test]
fn ctrl_c_before_the_engine_says_it_prepares_asks_whether_to_stop_before_the_first_step() {
    let mut screen = running();

    screen.key(ctrl('c'));

    assert_eq!(
        text(&screen),
        prepared_page(
            "running",
            Some("…"),
            ["·", "·", "·", "·"],
            &[],
            ASKING_BEFORE_BAR
        )
    );
}

#[test]
fn ctrl_c_while_preparing_asks_whether_to_stop_before_the_first_step() {
    let mut screen = running();
    heard(&mut screen, [preparing()]);
    let page = |bar| prepared_page("running", Some("…"), ["·", "·", "·", "·"], &[], bar);

    screen.key(ctrl('c'));
    assert_eq!(text(&screen), page(ASKING_BEFORE_BAR));
    screen.key(press('n'));
    assert_eq!(text(&screen), page(PREPARING_BAR));
    screen.key(ctrl('c'));
    let yes = screen.key(press('y'));
    assert!(matches!(yes, Step::Stop), "{yes:?}");
    assert_eq!(text(&screen), page(STOPPING_BEFORE_BAR));
    screen.key(ctrl('c'));
    assert_eq!(text(&screen), page(WAITING_BEFORE_BAR));
}

#[test]
fn a_question_open_when_the_first_step_starts_asks_about_after_that_step() {
    let mut screen = running();
    heard(&mut screen, [preparing()]);
    screen.key(ctrl('c'));

    heard(&mut screen, [started(0)]);

    assert_eq!(
        text(&screen),
        prepared_page("running", Some("✓"), ["…", "·", "·", "·"], &[], ASKING_BAR)
    );
}

// The plan page of a rerun that first records what a killed run left, and `y` said.
fn rerun_after_a_kill() -> Screen {
    let orchard = ServerName::try_from("orchard".to_owned()).unwrap();
    let mut plan = orchard_plan();
    plan.steps
        .insert(0, PlanStep::left_behind(&[orchard], false));
    let mut screen = planned(plan);
    screen.key(press('y'));
    screen
}

#[test]
fn a_rerun_that_first_records_what_a_killed_run_left_prepares_after_that_and_stops_after_a_step() {
    // What the engine said, and the prepare row's mark: it runs once the record is done.
    let table = [
        ("the yes", vec![], "·"),
        ("the record of what was left", vec![started(0)], "·"),
        (
            "the preparation after it",
            vec![started(0), done(0), preparing()],
            "…",
        ),
    ];
    for (case, events, mark) in table {
        let mut screen = rerun_after_a_kill();
        heard(&mut screen, events);

        screen.key(ctrl('c'));

        let page = text(&screen);
        let prepare = format!(
            "  {mark:<4}{:<20}read 1Password, plan; nothing changes",
            "prepare"
        );
        assert!(page.contains(&prepare), "{case}: {page}");
        assert!(page.contains(ASKING_BAR), "{case}: {page}");
    }
}

#[test]
fn a_rerun_that_first_records_what_a_killed_run_left_shows_that_row_first_and_prepares_after_it() {
    let mut screen = rerun_after_a_kill();

    heard(&mut screen, [started(0), done(0), preparing()]);

    let rule = rule();
    let rows = [
        " drydock ─ new server \"orchard\" ─ running",
        &rule,
        "  ✓   1Password  record   server: orchard (left by an earlier run)",
        "  …   prepare             read 1Password, plan; nothing changes",
        "  ·   Vultr      create   server orchard (add 2, change 0, destroy 0)",
        "  ·   Tailscale  wait     orchard joins the tailnet",
        "  ·   orchard    check    admin login",
        "  ·   1Password  record   server orchard",
    ];
    assert_eq!(text(&screen), page(&rows, RUNNING_BAR));
}

#[test]
fn a_rerun_stopped_in_its_preparation_says_that_what_a_killed_run_left_is_recorded() {
    let mut screen = rerun_after_a_kill();
    heard(
        &mut screen,
        [started(0), done(0), preparing(), finished(Ending::Stopped)],
    );
    screen.on(Msg::Ran(Ok(with_orchard())));

    let page = text(&screen);

    assert!(
        page.contains("Saved so far. Run again for the rest."),
        "{page}"
    );
}

#[test]
fn a_rerun_whose_record_of_what_was_left_failed_never_prepared() {
    let mut screen = rerun_after_a_kill();
    heard(
        &mut screen,
        [started(0), failed(0, "no"), finished(Ending::Failed)],
    );
    screen.on(Msg::Ran(Ok(with_orchard())));

    let page = text(&screen);

    let prepare = format!(
        "  ·   {:<20}read 1Password, plan; nothing changes",
        "prepare"
    );
    assert!(page.contains(&prepare), "{page}");
}
