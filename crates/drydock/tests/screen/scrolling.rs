use crossterm::event::{KeyCode, KeyEvent};
use drydock::engine::plan::{Account, Plan, Verb};
use drydock::screen::Screen;

use super::new_server::{plan_step, planned};
use super::*;

const SCROLL: &str = "Up/Down or j/k, PgUp/PgDn scroll";
const PLAN_BAR: &str = "n cancel   ? help";

// Steps of one row each: with the title, a blank row and the three foot rows, as many rows and
// five, for a page that holds 20.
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

fn step_rows(steps: usize, label: impl Fn(usize) -> String) -> Vec<String> {
    (1..=steps)
        .map(|i| format!("  {:<4}Vultr      create   target {i}", label(i)))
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
    rows.extend(step_rows(steps, |i| format!("{i}.")));
    rows.extend([
        String::new(),
        "  Hand steps: 0".to_owned(),
        "  Writes to 1Password: 0".to_owned(),
    ]);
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
            format!("11 more below   {SCROLL}"),
        ),
        (
            "one down",
            vec![press('j')],
            1,
            format!("1 more above, 10 more below   {SCROLL}"),
        ),
        (
            "down, down, up",
            vec![key(KeyCode::Down), key(KeyCode::Down), press('k')],
            1,
            format!("1 more above, 10 more below   {SCROLL}"),
        ),
        (
            "up from the start",
            vec![key(KeyCode::Up)],
            0,
            format!("11 more below   {SCROLL}"),
        ),
        (
            "down past the end and one up",
            [down(40), vec![key(KeyCode::Up)]].concat(),
            10,
            format!("10 more above, 1 more below   {SCROLL}"),
        ),
        (
            "a page down stops at the end",
            vec![key(KeyCode::PageDown)],
            11,
            format!("11 more above   {SCROLL}"),
        ),
        (
            "down past the end",
            down(40),
            11,
            format!("11 more above   {SCROLL}"),
        ),
        (
            "a page down and a page up",
            vec![key(KeyCode::PageDown), key(KeyCode::PageUp)],
            0,
            format!("11 more below   {SCROLL}"),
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
    let header = plan_header(15);
    let mut fits: Vec<&str> = vec![&header, &rule];
    let rows = plan_rows(15);
    fits.extend(rows.iter().map(String::as_str));
    let one_over = planned(plan_of(16));
    let exact = planned(plan_of(15));

    assert_eq!(text(&exact), page(&fits, PLAN_BAR));
    assert_eq!(
        text(&one_over),
        long_page(
            &plan_header(16),
            &plan_rows(16),
            0,
            &format!("2 more below   {SCROLL}"),
            PLAN_BAR
        )
    );
}
