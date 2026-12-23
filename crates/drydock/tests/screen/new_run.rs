use crossterm::event::KeyCode;
use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::{Account, Plan, Step as PlanStep, Verb};
use drydock::screen::{Home, Msg, Screen, ServerRow, Step};
use drydock_core::error::{Error, Result};

use super::home::{BAR_WITH_ROWS, HEAD, HEADER, TAIL};
use super::new_server::{
    HINT, action, form_page, orchard_plan, plan_page, planned, planning_page, unlocked,
};
use super::*;

pub(super) const RUNNING_BAR: &str = "Ctrl-c stop after this step   d details   l output   ? help";
pub(super) const PREPARING_BAR: &str =
    "Ctrl-c stop before the first step   d details   l output   ? help";

// The run page of `orchard_plan`: the state in the header, a mark for each step, then `tail`.
pub(super) fn run_page(state: &str, marks: [&str; 4], tail: &[&str], bar: &str) -> String {
    // The preparation runs until a step has started.
    let prepare = if state == "running" && marks == ["·", "·", "·", "·"] {
        "…"
    } else {
        "✓"
    };
    prepared_page(state, Some(prepare), marks, tail, bar)
}

// `run_page` with the `prepare` row's mark given, above the steps.
pub(super) fn prepared_page(
    state: &str,
    prepare: Option<&str>,
    marks: [&str; 4],
    tail: &[&str],
    bar: &str,
) -> String {
    let rule = rule();
    let mut top = vec![
        header(&format!(" drydock ─ new server ─ {state}"), "orchard"),
        rule,
    ];
    top.extend(prepare.map(|mark| format!("  {mark} prepare")));
    let rows = [
        format!(
            "  {} 1.  Vultr      create   server orchard (add 2, change 0, destroy 0)",
            marks[0]
        ),
        format!(
            "  {} 2.  Tailscale  wait     orchard joins the tailnet",
            marks[1]
        ),
        format!("  {} 3.  orchard    check    admin login", marks[2]),
        format!("  {} 4.  1Password  record   server orchard", marks[3]),
    ];
    for (row, mark) in rows.into_iter().zip(marks) {
        top.push(row);
        // A step that is running says for how long, from the clock the run has.
        if mark == "…" && state == "running" {
            top.push(format!("{:28}running, 0 s so far", ""));
        }
    }
    top.extend(tail.iter().map(|row| (*row).to_owned()));
    let top: Vec<&str> = top.iter().map(String::as_str).collect();
    page(&top, bar)
}

// The plan page of `orchard`, and `y` said.
pub(super) fn running() -> Screen {
    let mut screen = planned(orchard_plan());
    screen.key(press('y'));
    screen
}

#[test]
fn y_on_the_plan_page_runs_the_plan_that_was_shown_and_draws_every_step_unstarted() {
    let mut screen = planned(orchard_plan());
    assert_eq!(
        text(&screen),
        plan_page("y do it   n cancel   ? help"),
        "the plan page is where y is heard"
    );

    let step = screen.key(press('y'));

    let Step::Run(asked, plan) = step else {
        panic!("{step:?}")
    };
    assert_eq!(asked, action("orchard", None, None));
    assert_eq!(plan, orchard_plan());
    assert_eq!(
        text(&screen),
        run_page("running", ["·", "·", "·", "·"], &[], PREPARING_BAR)
    );
}

fn event(event: Event) -> Msg {
    Msg::Progress(event)
}

pub(super) fn preparing() -> Msg {
    event(Event::Preparing)
}

pub(super) fn started(step: usize) -> Msg {
    event(Event::StepStarted { step })
}

pub(super) fn done(step: usize) -> Msg {
    event(Event::StepDone { step })
}

pub(super) fn by_hand(step: usize) -> Msg {
    event(Event::StepByHand { step })
}

pub(super) fn failed(step: usize, message: &str) -> Msg {
    event(Event::StepFailed {
        step,
        message: message.to_owned(),
    })
}

pub(super) fn note(message: &str) -> Msg {
    event(Event::Note {
        message: message.to_owned(),
    })
}

pub(super) fn finished(ending: Ending) -> Msg {
    event(Event::Finished { ending })
}

pub(super) fn heard(screen: &mut Screen, messages: impl IntoIterator<Item = Msg>) {
    for msg in messages {
        screen.on(msg);
    }
}

#[test]
fn an_event_marks_the_step_it_names_and_the_last_event_of_a_step_wins() {
    let table: [(&str, Vec<Msg>, [&str; 4]); 7] = [
        ("a step started", vec![started(0)], ["…", "·", "·", "·"]),
        (
            "three events",
            vec![started(0), done(0), started(1)],
            ["✓", "…", "·", "·"],
        ),
        (
            "a step failed",
            vec![started(0), failed(0, "no")],
            ["✗", "·", "·", "·"],
        ),
        (
            "a step done that was not started",
            vec![done(1)],
            ["·", "✓", "·", "·"],
        ),
        (
            "started again after it failed",
            vec![failed(0, "no"), started(0)],
            ["…", "·", "·", "·"],
        ),
        (
            "failed after it was done",
            vec![done(3), failed(3, "no")],
            ["·", "·", "·", "✗"],
        ),
        (
            "the end of the run is not yet the page's",
            vec![started(0), done(0), finished(Ending::Done)],
            ["✓", "·", "·", "·"],
        ),
    ];
    for (case, events, marks) in table {
        let mut screen = running();

        heard(&mut screen, events);

        assert_eq!(
            text(&screen),
            run_page("running", marks, &[], RUNNING_BAR),
            "{case}"
        );
    }
}

#[test]
fn an_event_for_a_step_the_plan_lacks_marks_no_step_and_ends_the_preparation() {
    let mut screen = running();

    heard(
        &mut screen,
        [started(4), done(4), failed(7, "no"), started(usize::MAX)],
    );

    assert_eq!(
        text(&screen),
        prepared_page("running", Some("✓"), ["·", "·", "·", "·"], &[], RUNNING_BAR)
    );
}

#[test]
fn a_note_is_drawn_below_the_steps_wrapped_and_the_next_note_follows_it() {
    let mut screen = running();
    let long = format!("{} {}", "word ".repeat(16).trim_end(), "x".repeat(90));

    heard(&mut screen, [note("the machine waits"), note(&long)]);

    let tail = [
        "",
        "  the machine waits",
        "  word word word word word word word word word word word word word word word",
        "  word",
        &format!("  {}", "x".repeat(76)),
        &format!("  {}", "x".repeat(14)),
    ];
    assert_eq!(
        text(&screen),
        run_page("running", ["·", "·", "·", "·"], &tail, PREPARING_BAR)
    );
}

#[test]
fn the_footnote_of_a_step_is_marked_on_its_row_and_drawn_below_the_steps() {
    let mut plan = orchard_plan();
    plan.steps[1].footnote = Some("approve it in the console".to_owned());
    let mut screen = planned(plan);

    screen.key(press('y'));

    let rows = [
        &header(" drydock ─ new server ─ running", "orchard"),
        &rule(),
        "  … prepare",
        "  · 1.  Vultr      create   server orchard (add 2, change 0, destroy 0)",
        "  · 2.  Tailscale  wait     orchard joins the tailnet  *",
        "  · 3.  orchard    check    admin login",
        "  · 4.  1Password  record   server orchard",
        "",
        "  * step 2: approve it in the console",
    ];
    assert_eq!(text(&screen), page(&rows, PREPARING_BAR));
}

pub(super) const ASKING_BAR: &str = "Stop after this step?   y stop   n or Esc go on";
const STOPPING_BAR: &str = "Stopping after this step …   drydock never cuts a step halfway";

// The running page with its second step on, as Ctrl-c finds it.
pub(super) fn on_the_second_step() -> Screen {
    let mut screen = running();
    heard(&mut screen, [started(0), done(0), started(1)]);
    screen
}

#[test]
fn ctrl_c_on_a_running_page_asks_whether_to_stop_and_y_stops_after_the_step() {
    let mut screen = on_the_second_step();

    assert!(is_stay(screen.key(ctrl('c'))));
    assert_eq!(
        text(&screen),
        run_page("running", ["✓", "…", "·", "·"], &[], ASKING_BAR)
    );
    let yes = screen.key(press('y'));

    assert!(matches!(yes, Step::Stop), "{yes:?}");
    assert_eq!(
        text(&screen),
        run_page("running", ["✓", "…", "·", "·"], &[], STOPPING_BAR)
    );
}

#[test]
fn n_or_esc_withdraws_the_question_and_no_other_key_answers_it() {
    for answer in [press('n'), key(KeyCode::Esc)] {
        let mut screen = on_the_second_step();
        screen.key(ctrl('c'));
        for other in [
            press('q'),
            press('d'),
            press('?'),
            press('r'),
            key(KeyCode::Enter),
        ] {
            assert!(is_stay(screen.key(other)));
            assert_eq!(
                text(&screen),
                run_page("running", ["✓", "…", "·", "·"], &[], ASKING_BAR)
            );
        }

        assert!(is_stay(screen.key(answer)));

        assert_eq!(
            text(&screen),
            run_page("running", ["✓", "…", "·", "·"], &[], RUNNING_BAR)
        );
    }
}

#[test]
fn no_press_quits_a_run_that_is_not_over_and_the_step_finishes_into_the_stopped_page() {
    let mut screen = on_the_second_step();
    screen.key(ctrl('c'));
    screen.key(press('y'));

    for _ in 0..2 {
        assert!(is_stay(screen.key(ctrl('c'))));
        assert_eq!(
            text(&screen),
            run_page(
                "running",
                ["✓", "…", "·", "·"],
                &[],
                "Waiting for this step to finish: drydock never cuts a step halfway"
            )
        );
    }
    heard(&mut screen, [done(1), finished(Ending::Stopped)]);
    screen.on(Msg::Ran(Ok(with_orchard())));
    assert!(text(&screen).starts_with(&header(" drydock ─ new server ─ stopped", "orchard")));
    assert!(is_quit(screen.key(ctrl('c'))));
}

#[test]
fn the_running_page_ignores_the_keys_of_an_ended_run() {
    let mut screen = running();
    let before = text(&screen);

    for key in [
        press('q'),
        press('r'),
        press('n'),
        key(KeyCode::Enter),
        key(KeyCode::Esc),
    ] {
        assert!(is_stay(screen.key(key)));
        assert_eq!(text(&screen), before);
    }
}

const DONE_BAR: &str = "Enter or q back to Cloud   d details   l output   ? help";
const AGAIN_BAR: &str = "r run again   q back to Cloud   d details   l output   ? help";
const REPLAN_BAR: &str = "r plan again   q back to Cloud   d details   l output   ? help";
const NOTE: &str = "the machine joins the tailnet by itself";
const REFUSED: &str = "the plan changed since it was shown; nothing was done: open it again";
const WORD: &str = "the vendor said no";
const WRITE_FAILED: &str = "not recorded: 1Password refused the write";
const AGAIN: &str = "  Run again for the rest.";
const SAVED_AGAIN: &str = "  Saved so far. Run again for the rest.";

fn through_done() -> Vec<Msg> {
    vec![
        started(0),
        done(0),
        started(1),
        done(1),
        started(2),
        done(2),
        started(3),
        done(3),
    ]
}

// What the store gives after the run: Home with the server in it.
pub(super) fn with_orchard() -> Home {
    Home {
        vault: VAULT.to_owned(),
        servers: vec![ServerRow {
            name: "orchard".to_owned(),
            address: "sgp vc2-1c-2gb".to_owned(),
            profiles: profiles(&["base", "private"]),
            state: "not checked".to_owned(),
            apps: Vec::new(),
            ..ServerRow::default()
        }],
        note: None,
        defaults: None,
        ..Home::default()
    }
}

// The Home page of `with_orchard`: a run leaves no note on it.
fn home_with_orchard() -> String {
    let rule = rule();
    let server = format!("> {:<18}{:<49}not checked", "orchard", "sgp vc2-1c-2gb");
    let profiles = format!("{:20}base, private", "");
    let mut top = vec![HEADER, &rule, HEAD, &server, &profiles];
    top.extend(TAIL);
    page(&top, BAR_WITH_ROWS)
}

// The run page after Ctrl-c if `stop`, then `events` and the store read back.
fn ended(stop: bool, events: Vec<Msg>, ran: Result<Home>) -> Screen {
    let mut screen = running();
    if stop {
        screen.key(ctrl('c'));
        screen.key(press('y'));
    }
    heard(&mut screen, events);
    screen.on(Msg::Ran(ran));
    screen
}

fn through_done_with(ending: Ending) -> Vec<Msg> {
    let mut events = through_done();
    events.push(finished(ending));
    events
}

fn done_events() -> Vec<Msg> {
    let mut events = through_done();
    events.extend([note(NOTE), finished(Ending::Done)]);
    events
}

fn counted_events() -> Vec<Msg> {
    let mut events = through_done();
    events.extend([note("orchard ran 2 steps"), finished(Ending::Done)]);
    events
}

fn stopped_events() -> Vec<Msg> {
    vec![
        started(0),
        done(0),
        started(3),
        done(3),
        finished(Ending::Stopped),
    ]
}

fn failed_events() -> Vec<Msg> {
    vec![
        started(0),
        failed(0, WORD),
        started(3),
        done(3),
        finished(Ending::Failed),
    ]
}

#[test]
fn an_ended_run_says_how_it_ended_and_what_to_do() {
    let long = ["word"; 30].join(" ");
    let wide = vec![
        failed(0, &"x".repeat(160)),
        done(3),
        finished(Ending::Failed),
    ];
    let two_failed = vec![
        failed(0, "first"),
        failed(1, &long),
        done(3),
        finished(Ending::Failed),
    ];
    let two_lines = vec![
        failed(
            0,
            "no response from orchard\nCheck that it is online, then run again",
        ),
        done(3),
        finished(Ending::Failed),
    ];
    let mut push = through_done();
    push.pop();
    push.extend([failed(3, WRITE_FAILED), finished(Ending::Failed)]);
    let mut noted = failed_events();
    noted.insert(0, note(NOTE));
    let table = [
        (
            "done",
            false,
            done_events(),
            Ok(with_orchard()),
            run_page(
                "done",
                ["✓", "✓", "✓", "✓"],
                &["", "  Done: 4 of 4 steps ran.", "", &format!("  {NOTE}")],
                DONE_BAR,
            ),
        ),
        (
            "done with the count of the server's steps",
            false,
            counted_events(),
            Ok(with_orchard()),
            run_page(
                "done",
                ["✓", "✓", "✓", "✓"],
                &[
                    "",
                    "  Done: 4 of 4 steps ran.",
                    "",
                    "  orchard ran 2 steps   l lists them",
                ],
                DONE_BAR,
            ),
        ),
        (
            "stopped after a step",
            true,
            stopped_events(),
            Ok(with_orchard()),
            run_page(
                "stopped",
                ["✓", "·", "·", "✓"],
                &[
                    "",
                    "  Stopped after step 1 at your word.",
                    "  step 1 done, steps 2-3 not reached, step 4 done",
                    SAVED_AGAIN,
                ],
                AGAIN_BAR,
            ),
        ),
        (
            "stopped while preparing",
            true,
            vec![preparing(), finished(Ending::Stopped)],
            Ok(Home {
                servers: Vec::new(),
                ..with_orchard()
            }),
            prepared_page(
                "stopped",
                Some("✓"),
                ["·", "·", "·", "·"],
                &[
                    "",
                    "  Stopped before the first step at your word.",
                    "  steps 1-4 not reached",
                    AGAIN,
                ],
                AGAIN_BAR,
            ),
        ),
        (
            "refused while preparing",
            false,
            vec![preparing()],
            Err(Error::failure(REFUSED)),
            prepared_page(
                "not started",
                Some("✗"),
                ["·", "·", "·", "·"],
                &["", &format!("  {REFUSED}")],
                REPLAN_BAR,
            ),
        ),
        (
            "stopped after two steps",
            true,
            vec![
                started(0),
                done(0),
                started(1),
                done(1),
                started(2),
                done(2),
                started(3),
                done(3),
                finished(Ending::Stopped),
            ],
            Ok(with_orchard()),
            run_page(
                "stopped",
                ["✓", "✓", "✓", "✓"],
                &[
                    "",
                    "  Stopped after step 3 at your word.",
                    "  steps 1-4 done",
                    SAVED_AGAIN,
                ],
                AGAIN_BAR,
            ),
        ),
        (
            "stopped though nobody asked",
            false,
            stopped_events(),
            Ok(with_orchard()),
            run_page(
                "stopped",
                ["✓", "·", "·", "✓"],
                &[
                    "",
                    "  Stopped after step 1.",
                    "  step 1 done, steps 2-3 not reached, step 4 done",
                    SAVED_AGAIN,
                ],
                AGAIN_BAR,
            ),
        ),
        (
            "ended without saying how",
            false,
            vec![started(0), done(0)],
            Ok(with_orchard()),
            run_page(
                "ended",
                ["✓", "·", "·", "·"],
                &[
                    "",
                    "  The run ended without saying how.",
                    "  step 1 done, steps 2-4 not reached",
                    AGAIN,
                ],
                AGAIN_BAR,
            ),
        ),
        (
            "a step failed",
            false,
            failed_events(),
            Ok(with_orchard()),
            run_page(
                "failed",
                ["✗", "·", "·", "✓"],
                &[
                    "",
                    &format!("  Step 1 failed: {WORD}"),
                    "  step 1 failed, steps 2-3 not reached, step 4 done",
                    SAVED_AGAIN,
                ],
                AGAIN_BAR,
            ),
        ),
        (
            "the record failed",
            false,
            push,
            Ok(with_orchard()),
            run_page(
                "failed",
                ["✓", "✓", "✓", "✗"],
                &[
                    "",
                    &format!("  Step 4 failed: {WRITE_FAILED}"),
                    "  steps 1-3 done, step 4 failed",
                    AGAIN,
                ],
                AGAIN_BAR,
            ),
        ),
        (
            "two steps failed",
            false,
            two_failed,
            Ok(with_orchard()),
            run_page(
                "failed",
                ["✗", "✗", "·", "✓"],
                &[
                    "",
                    "  Step 1 failed: first",
                    &format!("  Step 2 failed: {}", ["word"; 12].join(" ")),
                    &format!("  {}", ["word"; 15].join(" ")),
                    &format!("  {}", ["word"; 3].join(" ")),
                    "  steps 1-2 failed, step 3 not reached, step 4 done",
                    SAVED_AGAIN,
                ],
                AGAIN_BAR,
            ),
        ),
        (
            "a failure of two lines",
            false,
            two_lines,
            Ok(with_orchard()),
            run_page(
                "failed",
                ["✗", "·", "·", "✓"],
                &[
                    "",
                    "  Step 1 failed: no response from orchard",
                    "  Check that it is online, then run again",
                    "  step 1 failed, steps 2-3 not reached, step 4 done",
                    SAVED_AGAIN,
                ],
                AGAIN_BAR,
            ),
        ),
        (
            "a failure in one word wider than a row",
            false,
            wide,
            Ok(with_orchard()),
            run_page(
                "failed",
                ["✗", "·", "·", "✓"],
                &[
                    "",
                    "  Step 1 failed:",
                    &format!("  {}", "x".repeat(76)),
                    &format!("  {}", "x".repeat(76)),
                    &format!("  {}", "x".repeat(8)),
                    "  step 1 failed, steps 2-3 not reached, step 4 done",
                    SAVED_AGAIN,
                ],
                AGAIN_BAR,
            ),
        ),
        (
            "a note on a failed run",
            false,
            noted,
            Ok(with_orchard()),
            run_page(
                "failed",
                ["✗", "·", "·", "✓"],
                &[
                    "",
                    &format!("  Step 1 failed: {WORD}"),
                    "  step 1 failed, steps 2-3 not reached, step 4 done",
                    SAVED_AGAIN,
                    "",
                    &format!("  {NOTE}"),
                ],
                AGAIN_BAR,
            ),
        ),
        (
            "refused before it began",
            false,
            Vec::new(),
            Err(Error::failure(REFUSED)),
            prepared_page(
                "not started",
                Some("✗"),
                ["·", "·", "·", "·"],
                &["", &format!("  {REFUSED}")],
                REPLAN_BAR,
            ),
        ),
        (
            "the store could not be read back",
            false,
            through_done_with(Ending::Done),
            Err(Error::failure("1Password could not list the vault")),
            run_page(
                "done",
                ["✓", "✓", "✓", "✓"],
                &[
                    "",
                    "  Done: 4 of 4 steps ran.",
                    "  1Password could not be read back: 1Password could not list the vault",
                ],
                DONE_BAR,
            ),
        ),
    ];
    for (case, stop, events, ran, expected) in table {
        let screen = ended(stop, events, ran);

        assert_eq!(text(&screen), expected, "{case}");
    }
}

pub(super) fn done_page() -> Screen {
    ended(false, done_events(), Ok(with_orchard()))
}

pub(super) fn stopped_page() -> Screen {
    ended(true, stopped_events(), Ok(with_orchard()))
}

pub(super) fn failed_page() -> Screen {
    ended(false, failed_events(), Ok(with_orchard()))
}

fn refused_page() -> Screen {
    ended(false, Vec::new(), Err(Error::failure(REFUSED)))
}

fn unsaid_page() -> Screen {
    ended(false, Vec::new(), Ok(with_orchard()))
}

#[test]
fn an_ended_page_hears_only_the_keys_it_names_and_ctrl_c_quits_at_the_first_press() {
    let others = [press('x'), press('n'), press('y'), key(KeyCode::Esc)];
    let table = [
        ("done", done_page(), vec![press('r')]),
        ("stopped", stopped_page(), vec![key(KeyCode::Enter)]),
        ("failed", failed_page(), vec![key(KeyCode::Enter)]),
        ("refused", refused_page(), vec![key(KeyCode::Enter)]),
        ("unsaid", unsaid_page(), vec![key(KeyCode::Enter)]),
    ];
    for (case, mut screen, named_elsewhere) in table {
        let before = text(&screen);

        for silent in others.iter().cloned().chain(named_elsewhere) {
            assert!(is_stay(screen.key(silent)), "{case}");
            assert_eq!(text(&screen), before, "{case}");
        }

        assert!(is_quit(screen.key(ctrl('c'))), "{case}");
    }
}

#[test]
fn leaving_an_ended_run_shows_the_home_it_made_or_the_home_it_had_and_no_note_of_the_run() {
    let mut push = through_done();
    push.pop();
    push.extend([failed(3, WRITE_FAILED), finished(Ending::Failed)]);
    let mut push_and_note = vec![note(NOTE)];
    push_and_note.extend(through_done_with(Ending::Done));
    push_and_note.pop();
    push_and_note.extend([failed(3, WRITE_FAILED), finished(Ending::Failed)]);
    let before = text(&unlocked());
    // The page, the key that leaves it, and the Home that follows.
    let table = [
        (
            "done, by Enter",
            done_page(),
            key(KeyCode::Enter),
            home_with_orchard(),
        ),
        ("done, by q", done_page(), press('q'), home_with_orchard()),
        ("stopped", stopped_page(), press('q'), home_with_orchard()),
        ("failed", failed_page(), press('q'), home_with_orchard()),
        (
            "the record failed",
            ended(false, push, Ok(with_orchard())),
            press('q'),
            home_with_orchard(),
        ),
        (
            "the record failed and a note came",
            ended(false, push_and_note, Ok(with_orchard())),
            press('q'),
            home_with_orchard(),
        ),
        (
            "ended without saying how",
            unsaid_page(),
            press('q'),
            home_with_orchard(),
        ),
        (
            "refused: no change",
            refused_page(),
            press('q'),
            before.clone(),
        ),
        (
            "read back failed: no change",
            ended(
                false,
                through_done_with(Ending::Done),
                Err(Error::failure("1Password could not list the vault")),
            ),
            key(KeyCode::Enter),
            before,
        ),
    ];
    for (case, mut screen, leave, home) in table {
        assert!(is_stay(screen.key(leave)), "{case}");

        assert_eq!(text(&screen), home, "{case}");
    }
}

#[test]
fn r_plans_the_same_action_again_and_what_the_engine_answers_is_heard_as_for_a_new_plan() {
    let form = form_page(
        "orchard_",
        HINT,
        HINT,
        &[
            "",
            "  The plan could not be made: another drydock is working",
        ],
    );
    for (case, make) in [
        ("stopped", stopped_page as fn() -> Screen),
        ("failed", failed_page),
        ("refused", refused_page),
        ("unsaid", unsaid_page),
    ] {
        let mut again = make();
        let step = again.key(press('r'));
        let Step::PlanServer(asked) = step else {
            panic!("{case}: {step:?}")
        };
        assert_eq!(asked, action("orchard", None, None), "{case}");
        assert_eq!(text(&again), planning_page(), "{case}");
        let mut shown = make();
        shown.key(press('r'));
        let mut error = make();
        error.key(press('r'));

        shown.on(Msg::ServerPlanned(Ok(orchard_plan())));
        error.on(Msg::ServerPlanned(Err(Error::failure(
            "another drydock is working",
        ))));

        assert_eq!(
            text(&shown),
            plan_page("y do it   n cancel   ? help"),
            "{case}"
        );
        assert_eq!(text(&error), form, "{case}");
        assert!(is_stay(shown.key(press('n'))), "{case}");
        let expected = if case == "refused" {
            text(&unlocked())
        } else {
            home_with_orchard()
        };
        assert_eq!(text(&shown), expected, "{case}");
    }
}

fn others_messages() -> Vec<Msg> {
    vec![
        Msg::ServerPlanned(Ok(orchard_plan())),
        Msg::ServerPlanned(Err(Error::failure("late"))),
        waiting(5.0),
        Msg::Unlocked(Ok(Some(Home::default()))),
        Msg::Unlocked(Ok(None)),
        Msg::Unlocked(Err(Error::failure("late"))),
        Msg::Created(Ok(Home::default())),
        Msg::Created(Err(Error::failure("late"))),
        Msg::Checked(Vec::new()),
    ]
}

#[test]
fn a_run_page_hears_only_the_runs_messages_and_an_ended_one_hears_none() {
    let mut running = running();
    let mut over = done_page();
    let own = vec![
        started(0),
        note("late"),
        finished(Ending::Failed),
        Msg::Ran(Ok(Home::default())),
        Msg::Ran(Err(Error::failure("late"))),
    ];
    let before = text(&over);

    heard(&mut running, others_messages());
    heard(&mut over, others_messages());
    heard(&mut over, own);

    assert_eq!(
        text(&running),
        run_page("running", ["·", "·", "·", "·"], &[], PREPARING_BAR)
    );
    assert_eq!(text(&over), before);
    over.key(press('q'));
    assert_eq!(text(&over), home_with_orchard());
}

fn scrolled_to_the_end(screen: &mut Screen) {
    for _ in 0..40 {
        screen.key(key(KeyCode::PageDown));
    }
}

#[test]
fn whatever_the_text_the_run_pages_keep_to_80_columns_and_the_rule_and_the_key_bar() {
    let long = "x".repeat(300);
    let words = ["word"; 400].join(" ");
    let mut many = orchard_plan();
    many.steps = (0..40)
        .map(|_| PlanStep {
            account: Account::Tailscale,
            verb: Verb::Wait,
            target: long.clone(),
            undo: None,
            server: None,
            footnote: None,
        })
        .collect();
    let run = |many: &Plan| {
        let mut screen = planned(many.clone());
        scrolled_to_the_end(&mut screen);
        screen.key(press('y'));
        screen
    };
    let mut noted = run(&many);
    heard(&mut noted, [started(0), done(1), note(&words)]);
    let mut failing = run(&many);
    heard(
        &mut failing,
        [
            failed(0, &words),
            failed(1, &long),
            finished(Ending::Failed),
        ],
    );
    failing.on(Msg::Ran(Err(Error::failure(words.clone()))));
    let mut refused = run(&many);
    refused.on(Msg::Ran(Err(Error::failure(words.clone()))));
    let pages = [
        ("running with a note", noted, "running"),
        ("failed", failing, "failed"),
        ("refused", refused, "not started"),
    ];
    for (case, mut screen, state) in pages {
        scrolled_to_the_end(&mut screen);
        for (width, height) in [(80, 24), (100, 30)] {
            let shown = rows(&screen, width, height);

            assert!(
                shown[0].starts_with(&format!(" drydock ─ new server ─ {state}")),
                "{case}: {}",
                shown[0]
            );
            let last = usize::from(height) - 1;
            assert!(shown.iter().all(|row| row.chars().count() <= 80), "{case}");
            assert_eq!(shown[last - 1], rule(), "{case}");
            assert!(shown[last].starts_with("  "), "{case}");
        }
    }
}
