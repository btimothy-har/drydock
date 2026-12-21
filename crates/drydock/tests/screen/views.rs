//! The help the plan page shows over itself.

use drydock::screen::Screen;

use super::new_server::{asked, orchard_plan, planned};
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
fn a_question_mark_shows_the_keys_of_the_plan_page_and_any_key_closes_them() {
    let mut screen = planned(orchard_plan());
    let before = text(&screen);
    let head = header(&screen);

    assert!(is_stay(screen.key(press('?'))));
    assert_eq!(
        text(&screen),
        help_page(
            &head,
            &["  n or Esc     cancel and go back to Home"],
            "  Nothing is changed by this page."
        )
    );

    // The key that closes it does not do what it does on the page.
    assert!(is_stay(screen.key(press('n'))));
    assert_eq!(text(&screen), before);
}

#[test]
fn a_question_mark_before_the_plan_is_shown_does_nothing() {
    let mut screen = asked();
    let before = text(&screen);

    assert!(is_stay(screen.key(press('?'))));

    assert_eq!(text(&screen), before);
}
