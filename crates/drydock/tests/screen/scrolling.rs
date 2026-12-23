use crossterm::event::{KeyCode, KeyEvent};
use drydock::engine::event::Event;
use drydock::engine::plan::{Account, Plan, Verb};
use drydock::screen::{Msg, Screen, Step};

use super::new_run::{PREPARING_BAR, RUNNING_BAR};
use super::new_server::{action, asked, orchard_plan, plan_page, plan_step, planned};
use super::*;

const SCROLL: &str = "Up/Down or j/k, PgUp/PgDn scroll";
const PLAN_BAR: &str = "y do it   n cancel   ? help";

// Steps of one row each: with the title, two blank rows and the Writes row, four rows more than
// the steps, for a page that holds 20.
fn plan_of(steps: usize) -> Plan {
    Plan {
        title: "Make server orchard.".to_owned(),
        steps: (1..=steps)
            .map(|i| plan_step(Account::Vultr, Verb::Create, &format!("target {i}"), None))
            .collect(),
    }
}

fn long_plan() -> Plan {
    plan_of(25)
}

// A row's label is padded to `width`: 4 on the plan page, 6 on the run page.
fn step_rows(steps: usize, width: usize, label: impl Fn(usize) -> String) -> Vec<String> {
    (1..=steps)
        .map(|i| format!("  {:<width$}Vultr      create   target {i}", label(i)))
        .collect()
}

// `rows` from the one at `top` on, as many as a page holds beside the row that counts the rest.
fn long_page(header: &str, rows: &[String], top: usize, counts: &str, bar: &str) -> String {
    let mut lines = vec![header.to_owned(), rule()];
    lines.extend(rows[top..top + 19].iter().cloned());
    lines.push(format!("  {counts}"));
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    page(&lines, bar)
}

fn plan_rows(steps: usize) -> Vec<String> {
    let mut rows = vec!["  Make server orchard.".to_owned(), String::new()];
    rows.extend(step_rows(steps, 4, |i| format!("{i}.")));
    rows.extend([String::new(), "  Writes to 1Password: 0".to_owned()]);
    rows
}

fn plan_header(steps: usize) -> String {
    format!(
        " drydock ─ new server \"orchard\" ─ plan{}{steps} steps",
        " ".repeat(33)
    )
}

fn long_plan_page(top: usize, counts: &str) -> String {
    long_page(&plan_header(25), &plan_rows(25), top, counts, PLAN_BAR)
}

fn pressed(screen: &mut Screen, keys: &[KeyEvent]) {
    for key in keys {
        screen.key(*key);
    }
}

fn down(times: usize) -> Vec<KeyEvent> {
    vec![key(KeyCode::Down); times]
}

#[test]
fn rows_past_the_page_scroll_and_the_page_counts_the_rows_out_of_sight() {
    let table = [
        (
            "at the start",
            vec![],
            0,
            format!("10 more below   {SCROLL}"),
        ),
        (
            "one down",
            vec![press('j')],
            1,
            format!("1 more above, 9 more below   {SCROLL}"),
        ),
        (
            "down, down, up",
            vec![key(KeyCode::Down), key(KeyCode::Down), press('k')],
            1,
            format!("1 more above, 9 more below   {SCROLL}"),
        ),
        (
            "up from the start",
            vec![key(KeyCode::Up)],
            0,
            format!("10 more below   {SCROLL}"),
        ),
        (
            "down past the end and one up",
            [down(40), vec![key(KeyCode::Up)]].concat(),
            9,
            format!("9 more above, 1 more below   {SCROLL}"),
        ),
        (
            "a page down stops at the end",
            vec![key(KeyCode::PageDown)],
            10,
            format!("10 more above   {SCROLL}"),
        ),
        (
            "down past the end",
            down(40),
            10,
            format!("10 more above   {SCROLL}"),
        ),
        (
            "a page down and a page up",
            vec![key(KeyCode::PageDown), key(KeyCode::PageUp)],
            0,
            format!("10 more below   {SCROLL}"),
        ),
    ];
    for (case, keys, top, counts) in table {
        let mut screen = planned(long_plan());

        pressed(&mut screen, &keys);

        assert_eq!(text(&screen), long_plan_page(top, &counts), "{case}");
    }
}

#[test]
fn a_plan_of_exactly_a_page_needs_no_scrolling_and_one_row_more_does() {
    let rule = rule();
    let header = plan_header(16);
    let mut fits: Vec<&str> = vec![&header, &rule];
    let rows = plan_rows(16);
    fits.extend(rows.iter().map(String::as_str));
    let mut one_over = planned(plan_of(17));
    let mut exact = planned(plan_of(16));

    assert_eq!(text(&exact), page(&fits, PLAN_BAR));
    assert_eq!(
        text(&one_over),
        long_page(
            &plan_header(17),
            &plan_rows(17),
            0,
            &format!("2 more below   {SCROLL}"),
            PLAN_BAR
        )
    );
    assert!(matches!(exact.key(press('y')), Step::Run(..)));
    assert!(is_stay(one_over.key(press('y'))));
}

#[test]
fn a_y_before_the_last_row_was_on_screen_does_nothing_and_says_why() {
    let mut screen = planned(long_plan());
    pressed(&mut screen, &down(9));

    let step = screen.key(press('y'));

    assert!(is_stay(step));
    assert_eq!(
        text(&screen),
        long_plan_page(
            9,
            "9 more above, 1 more below: look through to the last row first"
        )
    );
    screen.key(press('j'));
    assert_eq!(
        text(&screen),
        long_plan_page(10, &format!("10 more above   {SCROLL}"))
    );
}

#[test]
fn a_scroll_key_before_the_plan_arrives_does_not_count_as_having_seen_its_end() {
    let mut screen = asked();
    pressed(&mut screen, &[key(KeyCode::Down), key(KeyCode::PageDown)]);
    screen.on(Msg::ServerPlanned(Ok(long_plan())));

    let step = screen.key(press('y'));

    assert!(is_stay(step));
    assert_eq!(
        text(&screen),
        long_plan_page(0, "10 more below: look through to the last row first")
    );
}

#[test]
fn a_y_once_the_last_row_has_been_on_screen_runs_the_plan_even_after_scrolling_back() {
    let table = [
        ("at the end", vec![key(KeyCode::PageDown)]),
        ("one row at a time", down(10)),
        (
            "and back to the top",
            vec![key(KeyCode::PageDown), key(KeyCode::PageUp)],
        ),
    ];
    for (case, keys) in table {
        let mut screen = planned(long_plan());
        pressed(&mut screen, &keys);

        let step = screen.key(press('y'));

        let Step::Run(asked, plan) = step else {
            panic!("{case}: {step:?}")
        };
        assert_eq!(asked, action("orchard", None, None), "{case}");
        assert_eq!(plan, long_plan(), "{case}");
    }
}

#[test]
fn a_plan_that_fits_the_page_ignores_the_scroll_keys_and_a_y_runs_it() {
    let mut screen = planned(orchard_plan());

    pressed(
        &mut screen,
        &[
            key(KeyCode::Down),
            key(KeyCode::Up),
            key(KeyCode::PageDown),
            key(KeyCode::PageUp),
            press('j'),
            press('k'),
        ],
    );

    assert_eq!(text(&screen), plan_page(PLAN_BAR));
    assert!(matches!(screen.key(press('y')), Step::Run(..)));
}

#[test]
fn a_run_longer_than_the_page_scrolls_with_its_marks() {
    let run_header = header(" drydock ─ new server ─ running", "orchard");
    let mut screen = planned(long_plan());
    pressed(&mut screen, &[key(KeyCode::PageDown)]);
    screen.key(press('y'));
    let prepare = |mark| format!("  {mark} prepare");
    let mut rows = vec![prepare("…")];
    rows.extend(step_rows(25, 6, |i| format!("· {i}.")));
    let started = |step| Msg::Progress(Event::StepStarted { step });
    let first_page = long_page(
        &run_header,
        &rows,
        0,
        &format!("7 more below   {SCROLL}"),
        PREPARING_BAR,
    );
    assert_eq!(text(&screen), first_page);

    pressed(&mut screen, &[key(KeyCode::PageDown)]);
    screen.on(started(24));

    rows[0] = prepare("✓");
    rows[25] = "  … 25. Vultr      create   target 25".to_owned();
    rows.insert(26, format!("{:28}running, 0 s so far", ""));
    assert_eq!(
        text(&screen),
        long_page(
            &run_header,
            &rows,
            7,
            &format!("7 more above, 1 more below   {SCROLL}"),
            RUNNING_BAR
        )
    );
}

#[test]
fn the_details_of_a_long_run_scroll_from_the_top_and_d_goes_back_to_the_steps_from_the_top() {
    let header = header(" drydock ─ new server ─ running", "orchard");
    let bar = "d or Esc back to the run   Up/Down j/k scroll   ? help";
    let mut screen = planned(long_plan());
    pressed(&mut screen, &[key(KeyCode::PageDown)]);
    screen.key(press('y'));
    let steps = text(&screen);
    let details: Vec<String> = step_rows(25, 6, |i| format!("· {i}."))
        .into_iter()
        .flat_map(|row| [row, format!("{}waiting", " ".repeat(28))])
        .collect();

    screen.key(press('d'));
    let first = text(&screen);
    pressed(&mut screen, &[key(KeyCode::PageDown)]);

    assert_eq!(
        first,
        long_page(
            &header,
            &details,
            0,
            &format!("31 more below   {SCROLL}"),
            bar
        )
    );
    assert_eq!(
        text(&screen),
        long_page(
            &header,
            &details,
            19,
            &format!("19 more above, 12 more below   {SCROLL}"),
            bar
        )
    );
    screen.key(press('d'));
    assert_eq!(text(&screen), steps);
}
