//! The views of the plan and run pages that the bar does not show at once: the help, the details
//! and the output.

use std::time::Duration;

use crossterm::event::{KeyEvent, KeyModifiers};
use drydock::engine::event::{Ending, Event};
use drydock::screen::{Msg, Screen};

use drydock::engine::plan::{Account, Plan, Verb};

use super::new_run::{
    ASKING_BAR, by_hand, done, done_page, failed, failed_page, finished, heard, on_the_second_step,
    run_page, running, started, stopped_page, with_orchard,
};
use super::new_server::{asked, orchard_plan, plan_step, planned};
use super::*;

const HELP_BAR: &str = "Any key closes this page";
const LEARNS: &str = "  At the first login drydock learns the server's host key and records it.";
const SCROLL: [&str; 3] = [
    "  Up/Down j/k  scroll a row",
    "  PgUp/PgDn    scroll a page",
    "  ?            this page; any key closes it",
];

// The first row of the screen: the header stays when the help is over the page.
fn header(screen: &Screen) -> String {
    text(screen).lines().next().unwrap().to_owned()
}

fn help_page(header: &str, keys: &[&str], after: &str) -> String {
    let rule = rule();
    let mut top = vec![header, &rule, "  Keys on this page", ""];
    top.extend(keys);
    top.extend(SCROLL);
    if !after.is_empty() {
        top.extend(["", after]);
    }
    top.extend(["", LEARNS]);
    page(&top, HELP_BAR)
}

#[test]
fn a_question_mark_shows_the_keys_of_the_page_it_is_on_and_any_key_closes_them() {
    let ask_to_stop =
        "  Ctrl-c       ask whether to stop after this step; y stops, n or Esc goes on";
    let ask_to_stop_before =
        "  Ctrl-c       ask to stop before the first step; y stops, n or Esc goes on";
    let details = "  d            details: each step's state and time; d or Esc goes back";
    let output = "  l            output: what each step's program said; l or Esc goes back";
    let over = [
        "  r            plan again, for a new plan and a new yes (not when done)",
        "  Enter or q   back to Home, read again from 1Password (Enter: when done)",
        details,
        output,
    ];
    let table: [(&str, Screen, Vec<&str>, &str); 5] = [
        (
            "plan",
            planned(orchard_plan()),
            vec![
                "  y            do the plan: the one yes (after the last row was on screen)",
                "  n or Esc     cancel and go back to Home",
            ],
            "  Nothing is changed before the yes.",
        ),
        (
            "preparing",
            running(),
            vec![ask_to_stop_before, details, output],
            "  A step is never cut halfway: drydock waits for it to finish.",
        ),
        (
            "running",
            on_the_second_step(),
            vec![ask_to_stop, details, output],
            "  A step is never cut halfway: drydock waits for it to finish.",
        ),
        ("done", done_page(), over.to_vec(), ""),
        ("stopped", stopped_page(), over.to_vec(), ""),
    ];
    // A terminal that reports Shift with the key (the kitty protocol) sends `?` with SHIFT set.
    let shifted = KeyEvent::new(KeyCode::Char('?'), KeyModifiers::SHIFT);
    for (case, mut screen, keys, after) in table {
        let question_mark = if case == "stopped" {
            shifted
        } else {
            press('?')
        };
        let before = text(&screen);
        let head = header(&screen);

        assert!(is_stay(screen.key(question_mark)), "{case}");
        assert_eq!(text(&screen), help_page(&head, &keys, after), "{case}");

        // The key that closes it does not do what it does on the page.
        assert!(is_stay(screen.key(press('y'))), "{case}");
        assert_eq!(text(&screen), before, "{case}");
    }
}

fn tick(seconds: u64) -> Msg {
    Msg::Tick(Duration::from_secs(seconds))
}

// The details page of `orchard_plan`: each step's rows with what its state says under them.
fn details_page(state: &str, marks: [&str; 4], says: [&str; 4], bar: &str) -> String {
    let header = format!(" drydock ─ new server \"orchard\" ─ {state}");
    let rule = rule();
    let under = " ".repeat(26);
    let says = says.map(|says| format!("{under}{says}"));
    let rows = [
        format!(
            "  {}   Vultr      create   server orchard (add 2, change 0, destroy 0)",
            marks[0]
        ),
        format!(
            "  {}   Tailscale  wait     orchard joins the tailnet",
            marks[1]
        ),
        format!("  {}   orchard    check    admin login", marks[2]),
        format!("  {}   1Password  record   server orchard", marks[3]),
    ];
    page(
        &[
            &header, &rule, &rows[0], &says[0], &rows[1], &says[1], &rows[2], &says[2], &rows[3],
            &says[3],
        ],
        bar,
    )
}

const DETAILS_BAR: &str = "d or Esc back to the run   Up/Down j/k scroll   ? help";

#[test]
fn d_shows_each_step_with_its_state_and_time_that_the_ticks_move() {
    let mut screen = running();
    heard(
        &mut screen,
        [started(0), tick(3), done(0), started(1), tick(12)],
    );

    assert!(is_stay(screen.key(press('d'))));

    assert_eq!(
        text(&screen),
        details_page(
            "running",
            ["✓", "…", "·", "·"],
            ["took 3 s", "running, 12 s so far", "waiting", "waiting"],
            DETAILS_BAR
        )
    );
    screen.on(tick(65));
    assert!(text(&screen).contains("running, 1 min 17 s so far"));
}

#[test]
fn a_running_step_says_under_its_row_how_long_it_has_run_until_it_is_done() {
    let mut screen = running();
    heard(&mut screen, [started(0), tick(65)]);

    let under = format!("{:26}running, 1 min 5 s so far", "");
    assert!(text(&screen).contains(&under), "{}", text(&screen));

    heard(&mut screen, [done(0)]);

    assert!(!text(&screen).contains("so far"), "{}", text(&screen));
}

#[test]
fn the_details_of_a_run_that_is_over_say_which_step_failed_after_how_long_and_which_were_not_reached()
 {
    let mut screen = running();
    heard(
        &mut screen,
        [
            started(0),
            tick(3),
            done(0),
            started(1),
            tick(4),
            failed(1, "no route"),
            finished(Ending::Failed),
        ],
    );
    screen.on(Msg::Ran(Ok(with_orchard())));

    screen.key(press('d'));

    assert_eq!(
        text(&screen),
        details_page(
            "failed",
            ["✓", "✗", "·", "·"],
            [
                "took 3 s",
                "failed after 4 s: no route",
                "not reached",
                "not reached",
            ],
            DETAILS_BAR
        )
    );
}

fn said(step: usize, line: &str) -> Msg {
    Msg::Progress(Event::Output {
        step,
        line: line.to_owned(),
    })
}

#[test]
fn l_shows_what_each_step_said_under_its_row_leaves_out_the_silent_steps_and_ignores_a_step_the_plan_lacks()
 {
    let mut screen = running();
    let long = ["word"; 20].join(" ");
    heard(
        &mut screen,
        [
            said(0, "… 3 earlier lines"),
            said(0, "opentofu_instance.orchard: Creating..."),
            said(3, &long),
            said(7, "nobody asked"),
        ],
    );

    assert!(is_stay(screen.key(press('l'))));

    let header = " drydock ─ new server \"orchard\" ─ running";
    let rule = rule();
    let wrapped = format!("    {}", ["word"; 14].join(" "));
    let rest = format!("    {}", ["word"; 6].join(" "));
    assert_eq!(
        text(&screen),
        page(
            &[
                header,
                &rule,
                "  1  Vultr create server orchard (add 2, change 0, destroy 0)",
                "    … 3 earlier lines",
                "    opentofu_instance.orchard: Creating...",
                "  4  1Password record server orchard",
                &wrapped,
                &rest,
            ],
            "l or Esc back to the run   Up/Down j/k scroll   ? help"
        )
    );
}

#[test]
fn l_says_so_when_no_step_has_said_anything() {
    let mut screen = running();

    screen.key(press('l'));

    assert!(text(&screen).contains("  No step has said anything yet."));
}

#[test]
fn a_step_target_wider_than_a_row_wraps_under_its_heading_on_the_output_page() {
    let target = ["word"; 24].join(" ");
    let plan = Plan {
        title: "Make server orchard.".to_owned(),
        steps: vec![plan_step(Account::Vultr, Verb::Create, &target, None)],
    };
    let mut screen = planned(plan);
    screen.key(press('y'));
    heard(&mut screen, [said(0, "creating")]);

    screen.key(press('l'));

    let rows = rows(&screen, 80, 24);
    assert_eq!(
        rows[2..5],
        [
            format!("  1  Vultr create {}", ["word"; 12].join(" ")),
            format!("     {}", ["word"; 12].join(" ")),
            "    creating".to_owned(),
        ]
    );
}

#[test]
fn a_view_goes_back_to_the_steps_on_its_own_key_or_esc() {
    for (open, back) in [
        (press('d'), press('d')),
        (press('d'), key(KeyCode::Esc)),
        (press('l'), press('l')),
        (press('l'), key(KeyCode::Esc)),
    ] {
        let mut screen = running();
        let steps = text(&screen);
        screen.key(open);

        assert!(is_stay(screen.key(back)));

        assert_eq!(text(&screen), steps);
    }
}

#[test]
fn the_keys_that_leave_a_finished_run_do_nothing_in_a_view_until_it_goes_back() {
    let mut screen = failed_page();
    screen.key(press('d'));
    let details = text(&screen);

    for leaving in [press('q'), press('r'), key(KeyCode::Enter)] {
        assert!(is_stay(screen.key(leaving)));
        assert_eq!(text(&screen), details);
    }
}

#[test]
fn a_step_still_running_when_the_run_ended_is_named_in_its_row_and_the_details() {
    let mut screen = running();
    heard(&mut screen, [started(0), done(0), started(1)]);
    screen.on(Msg::Ran(Ok(with_orchard())));

    assert!(
        text(&screen).contains(
            "  As drydock saw it: step 1 done, step 2 was running, steps 3-4 not reached."
        )
    );
    screen.key(press('d'));
    assert!(text(&screen).contains("was running when the run ended"));
}

#[test]
fn a_stop_nobody_said_yes_to_is_not_called_the_persons_word() {
    let mut screen = running();
    screen.key(ctrl('c'));
    heard(
        &mut screen,
        [started(0), done(0), finished(Ending::Stopped)],
    );
    screen.on(Msg::Ran(Ok(with_orchard())));

    let page = text(&screen);

    assert!(page.contains("  Stopped after step 1.\n"), "{page}");
}

#[test]
fn a_question_mark_before_the_plan_is_shown_does_nothing() {
    let mut screen = asked();
    let before = text(&screen);

    assert!(is_stay(screen.key(press('?'))));

    assert_eq!(text(&screen), before);
}

#[test]
fn ctrl_c_with_the_help_open_closes_it_and_asks_the_question() {
    let mut screen = running();
    heard(&mut screen, [started(0)]);
    screen.key(press('?'));

    assert!(is_stay(screen.key(ctrl('c'))));

    assert_eq!(
        text(&screen),
        run_page("running", ["…", "·", "·", "·"], &[], ASKING_BAR)
    );
}

#[test]
fn control_characters_in_what_a_step_said_are_not_drawn() {
    let mut screen = running();
    heard(&mut screen, [said(0, "\u{1b}[31mred\u{1b}[0m\rback\tend")]);

    screen.key(press('l'));

    assert_eq!(rows(&screen, 80, 24)[3], "    [31mred[0m back end");
}

// A run of a plan of one OpenTofu step and `hand` steps by hand, past its first step.
fn run_with_hand_steps(hand: usize) -> Screen {
    let mut steps = vec![plan_step(Account::Vultr, Verb::Remove, "orchard", None)];
    for _ in 0..hand {
        steps.push(plan_step(Account::Server, Verb::ByHand, "remove it", None));
    }
    let mut screen = planned(Plan {
        title: "Destroy orchard.".to_owned(),
        steps,
    });
    screen.key(press('y'));
    heard(&mut screen, [started(0), done(0)]);
    screen
}

// The mark each of the first `steps` rows starts with.
fn marks(screen: &Screen, steps: usize) -> String {
    rows(screen, 80, 24)[3..3 + steps]
        .iter()
        .map(|row| row.trim_start().chars().next().unwrap())
        .collect()
}

#[test]
fn a_step_by_hand_has_its_own_mark_and_the_done_line_says_how_many_are_yours() {
    for (hand, shown, done_line) in [
        (0, "✓", "  Done: every step ran."),
        (
            1,
            "✓☐",
            "  Done: drydock's steps ran. 1 step is yours by hand, marked ☐.",
        ),
        (
            2,
            "✓☐☐",
            "  Done: drydock's steps ran. 2 steps are yours by hand, marked ☐.",
        ),
    ] {
        let mut screen = run_with_hand_steps(hand);
        assert_eq!(marks(&screen, 1 + hand), shown);

        heard(&mut screen, [finished(Ending::Done)]);
        screen.on(Msg::Ran(Ok(with_orchard())));

        assert_eq!(marks(&screen, 1 + hand), shown);
        assert!(text(&screen).contains(done_line), "{}", text(&screen));
    }
}

#[test]
fn the_details_of_a_step_by_hand_have_its_mark_and_say_it_is_yours() {
    let mut screen = run_with_hand_steps(1);

    screen.key(press('d'));

    let details = text(&screen);
    assert!(details.contains("\n  ☐ "), "{details}");
    assert!(details.contains("yours, by hand"), "{details}");
    assert!(!details.contains("waiting"), "{details}");
}

#[test]
fn the_help_names_the_mark_of_a_step_by_hand_only_when_the_plan_has_one() {
    for (hand, named) in [(1, true), (0, false)] {
        let mut screen = run_with_hand_steps(hand);

        screen.key(press('?'));

        assert_eq!(text(&screen).contains("☐ marks a step"), named);
    }
}

#[test]
fn a_failure_the_engine_reports_on_a_step_by_hand_keeps_its_cross_and_its_message() {
    let mut screen = run_with_hand_steps(1);
    heard(&mut screen, [started(1), failed(1, "no way")]);

    assert_eq!(marks(&screen, 2), "✓✗");
    screen.key(press('d'));
    assert!(text(&screen).contains("failed after"), "{}", text(&screen));
}

// A destroy whose removal from Tailscale ended as `removal` says, and then `after` happened.
fn destroy_with(removal: Msg, after: impl IntoIterator<Item = Msg>) -> Screen {
    let mut screen = planned(Plan {
        title: "Destroy orchard.".to_owned(),
        steps: vec![
            plan_step(Account::Vultr, Verb::Remove, "orchard", None),
            plan_step(
                Account::Tailscale,
                Verb::Remove,
                "the machine orchard",
                None,
            ),
            plan_step(Account::OnePassword, Verb::Record, "server orchard", None),
        ],
    });
    screen.key(press('y'));
    heard(&mut screen, [started(0), done(0), started(1), removal]);
    heard(&mut screen, after);
    screen.on(Msg::Ran(Ok(with_orchard())));
    screen
}

#[test]
fn a_step_that_ended_by_hand_is_marked_and_counted_like_a_plan_row_by_hand() {
    let mut screen = destroy_with(by_hand(1), [started(2), done(2), finished(Ending::Done)]);

    assert_eq!(marks(&screen, 3), "✓☐✓");
    assert!(
        text(&screen).contains("  Done: drydock's steps ran. 1 step is yours by hand, marked ☐."),
        "{}",
        text(&screen)
    );
    screen.key(press('d'));
    assert!(
        text(&screen).contains("yours, by hand"),
        "{}",
        text(&screen)
    );
    screen.key(press('d'));
    screen.key(press('?'));
    assert!(
        text(&screen).contains("☐ marks a step"),
        "{}",
        text(&screen)
    );
}

#[test]
fn a_destroy_that_failed_after_a_step_ended_by_hand_says_that_step_was_left_to_you() {
    let screen = destroy_with(
        by_hand(1),
        [
            started(2),
            failed(2, "the write was refused"),
            finished(Ending::Failed),
        ],
    );

    assert!(
        text(&screen).contains("step 1 done, step 2 left to you by hand, step 3 failed"),
        "{}",
        text(&screen)
    );
}
