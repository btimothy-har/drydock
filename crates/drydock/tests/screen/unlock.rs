use drydock::screen::{Msg, Step};

use super::home::{BAR as BAR_OF_HOME, HEADER};
use super::*;

const BAR: &str = "Tab local   r try again   q quit";
const WAITING: &str = "  Waiting for 1Password to approve this Mac …";
const COUNTDOWN: &str =
    "  Waiting for 1Password to approve this Mac …                       (47 s left)";
const NOTES: [&str; 2] = [
    "  One approval: drydock reads the operator item, your vendor credentials.",
    "  After that: reads of the vault, checks and writes.",
];

#[test]
fn a_new_screen_waits_for_1password_and_the_countdown_follows_the_workers_word() {
    let mut screen = unlock();
    let rule = rule();
    let before = page(
        &[
            HEADER,
            &rule,
            "  Unlocking",
            "",
            WAITING,
            "",
            NOTES[0],
            NOTES[1],
        ],
        BAR,
    );
    assert_eq!(text(&screen), before);

    screen.on(waiting(47.0));

    let after = page(
        &[
            HEADER,
            &rule,
            "  Unlocking",
            "",
            COUNTDOWN,
            "",
            NOTES[0],
            NOTES[1],
        ],
        BAR,
    );
    assert_eq!(text(&screen), after);
}

#[test]
fn the_countdown_counts_whole_seconds_rounded_up() {
    for (left, shown) in [
        (46.2, "(47 s left)"),
        (0.4, "(1 s left)"),
        (60.0, "(60 s left)"),
    ] {
        let mut screen = unlock();

        screen.on(waiting(left));

        assert!(rows(&screen, 80, 24)[4].ends_with(shown), "{left}");
    }
}

#[test]
fn a_failed_unlock_shows_op_s_words_wrapped_and_r_asks_again() {
    let mut screen = unlock();
    screen.on(waiting(30.0));

    failed(&mut screen);

    let rule = rule();
    let want = page(
        &[
            HEADER,
            &rule,
            "  Unlocking",
            "",
            "  1Password did not approve this Mac in 60 seconds; with several 1Password",
            "  accounts, set OP_ACCOUNT in your shell",
            "",
            NOTES[0],
            NOTES[1],
        ],
        BAR,
    );
    assert_eq!(text(&screen), want);
    assert!(matches!(screen.key(press('r')), Step::Retry));
    assert_eq!(rows(&screen, 80, 24)[4], WAITING);
}

#[test]
fn a_failure_too_long_for_the_page_is_cut_so_the_rule_and_key_bar_stay() {
    let mut screen = unlock();

    screen.on(Msg::Unlocked(Err(Error::failure(["word"; 400].join(" ")))));

    let shown = rows(&screen, 80, 24);
    assert_eq!(shown[22], rule());
    assert_eq!(shown[23], format!("  {BAR}"));
}

#[test]
fn a_word_longer_than_the_page_is_cut_at_column_80_even_on_a_bigger_terminal() {
    let mut screen = unlock();

    screen.on(Msg::Unlocked(Err(Error::failure("x".repeat(100)))));

    assert_eq!(rows(&screen, 100, 30)[4], format!("  {}", "x".repeat(78)));
}

#[test]
fn a_failure_text_with_control_characters_draws_none() {
    let mut screen = unlock();

    screen.on(Msg::Unlocked(Err(Error::failure(
        "bad \u{1b}]52;c;AAAA\u{7} news",
    ))));

    assert!(
        rows(&screen, 80, 24)
            .iter()
            .all(|row| !row.chars().any(char::is_control))
    );
}

#[test]
fn a_row_of_a_failure_holds_at_most_76_characters_of_words() {
    let fits = format!("{} {}", "x".repeat(37), "y".repeat(38));
    let splits = format!("{} {}", "x".repeat(38), "y".repeat(38));
    let split_rows = vec![
        format!("  {}", "x".repeat(38)),
        format!("  {}", "y".repeat(38)),
    ];
    for (message, want) in [
        (fits.clone(), vec![format!("  {fits}")]),
        (splits, split_rows),
    ] {
        let mut screen = unlock();

        screen.on(Msg::Unlocked(Err(Error::failure(message))));

        assert_eq!(rows(&screen, 80, 24)[4..4 + want.len()], want[..]);
    }
}

#[test]
fn r_while_still_waiting_does_nothing() {
    let mut screen = unlock();
    let before = text(&screen);

    assert!(is_stay(screen.key(press('r'))));

    assert_eq!(text(&screen), before);
}

#[test]
fn a_late_message_from_a_worker_that_was_left_behind_changes_nothing_off_the_unlock_page() {
    let mut screen = unlock();
    found(&mut screen);
    let before = text(&screen);

    screen.on(waiting(10.0));
    failed(&mut screen);
    found(&mut screen);
    missing(&mut screen);

    assert_eq!(text(&screen), before);
}

#[test]
fn q_quits_from_the_unlock_page_whether_waiting_or_failed() {
    let mut waiting_screen = unlock();
    let mut failed_screen = unlock();
    failed(&mut failed_screen);

    assert!(is_quit(waiting_screen.key(press('q'))));
    assert!(is_quit(failed_screen.key(press('q'))));
}

#[test]
fn the_worker_s_result_picks_the_next_page() {
    let mut empty = unlock();
    found(&mut empty);
    let mut first = unlock();
    missing(&mut first);

    assert_eq!(rows(&empty, 80, 24)[23].trim(), BAR_OF_HOME);
    assert_eq!(rows(&first, 80, 24)[0], " drydock ─ first start");
}

#[test]
fn a_message_that_is_not_a_result_of_this_page_is_ignored() {
    let mut screen = unlock();
    failed(&mut screen);
    let before = text(&screen);

    screen.on(Msg::Waiting(std::time::Duration::from_secs(5)));

    assert_eq!(text(&screen), before);
}
