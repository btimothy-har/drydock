//! The Cloudflare page opened by `c` on Home: the domains of the item when it is kept, else its
//! token field, what it shows while the credential is checked and kept, and where each way out leads.

use crossterm::event::KeyCode;
use drydock::cloudflare::Outcome;
use drydock::screen::{Cloudflare, Home, Msg, Screen, Step};
use drydock::vendor::Check;
use drydock_core::error::Error;
use drydock_core::types::Zone;

use super::apps::{home_of, public_lantern, tally};
use super::home;
use super::*;

const REFUSAL: &str = "Cloudflare is not set up: there is no item \"cloudflare\" in vault \"ops\". Set it up on the drydock screen, in a terminal (key c on Home); nothing was asked or written.";
const TOKEN: &str = "cf_TOKEN-0123.abc";
const DOTS: &str = "•••••••••••••••••";
const HEADER: &str = " drydock ─ Cloudflare";
const ASKING_BAR: &str = "Enter continue   Esc back";
const BACK_BAR: &str = "Enter or Esc back to Home";
const WORKING_BAR: &str = "Ctrl-c quit";
const CHECKING: &str = "  Checking each credential, read-only:";
const OK_LINE: &str = "   Cloudflare     ok   token valid; 1 domain found: example.test";
const NOT_WRITTEN: &str = "  Nothing was written to 1Password. Fix what failed, then press Enter.";

fn zones(names: &[&str]) -> Vec<Zone> {
    names
        .iter()
        .map(|name| Zone::try_from((*name).to_owned()).unwrap())
        .collect()
}

// Home as the unlock read it, with what it found of the Cloudflare item.
fn on_home(cloudflare: Cloudflare) -> Screen {
    let mut screen = Screen::new(Home::default());
    screen.on(Msg::Unlocked(Ok(Some(Home {
        vault: VAULT.to_owned(),
        cloudflare,
        ..Home::default()
    }))));
    screen
}

// The page of an item that is not set up, opened by `c`.
fn asking() -> Screen {
    let mut screen = on_home(Cloudflare::NotSet);
    screen.key(press('c'));
    screen.on(Msg::CloudflareRead(Cloudflare::NotSet));
    screen
}

// The page of an item that is kept, opened by `c`.
fn listing() -> Screen {
    let mut screen = on_home(Cloudflare::NotSet);
    screen.key(press('c'));
    screen.on(Msg::CloudflareRead(Cloudflare::Domains(zones(&[
        "example.test",
        "other.test",
    ]))));
    screen
}

// The page while the item is read again.
fn reading() -> Screen {
    let mut screen = on_home(Cloudflare::NotSet);
    screen.key(press('c'));
    screen
}

// The page with the token typed, Enter not yet pressed.
fn asked() -> Screen {
    let mut screen = asking();
    type_text(&mut screen, TOKEN);
    screen
}

fn submitted() -> (Screen, Step) {
    let mut screen = asked();
    let step = screen.key(key(KeyCode::Enter));
    (screen, step)
}

fn checking() -> Screen {
    submitted().0
}

// The page again after a check that failed.
fn failed() -> Screen {
    let mut screen = checking();
    screen.on(failed_check());
    screen.on(Msg::CloudflareKept(Ok(Outcome::CheckFailed)));
    screen
}

fn ok_check() -> Msg {
    Msg::CloudflareChecked(Check {
        what: "Cloudflare",
        outcome: Ok("token valid; 1 domain found: example.test".to_owned()),
    })
}

fn failed_check() -> Msg {
    Msg::CloudflareChecked(Check {
        what: "Cloudflare",
        outcome: Err("Cloudflare refused the token".to_owned()),
    })
}

fn made() -> Screen {
    let mut screen = checking();
    screen.on(ok_check());
    screen.on(Msg::CloudflareKept(Ok(Outcome::Made(zones(&[
        "example.test",
    ])))));
    screen
}

fn found() -> Screen {
    let mut screen = checking();
    screen.on(Msg::CloudflareKept(Ok(Outcome::AlreadyThere(zones(&[
        "example.test",
        "other.test",
    ])))));
    screen
}

// `token` is the cell as drawn; `below` is what follows a blank row.
fn asking_page(token: &str, below: &[&str]) -> String {
    let rule = rule();
    let token = format!("  Cloudflare API token      {token}_");
    let mut top = vec![
        HEADER,
        &rule,
        "  Cloudflare is not set up, and the public address of an app needs it.",
        "",
        "  drydock reads the domains the token can see in Cloudflare, read-only, then",
        "  keeps the token and the domains in 1Password as item \"cloudflare\" in vault",
        "  \"ops\".",
        "",
        &token,
    ];
    if !below.is_empty() {
        top.push("");
        top.extend(below);
    }
    page(&top, ASKING_BAR)
}

fn checking_page() -> String {
    let rule = rule();
    let top = [
        HEADER,
        &rule,
        "  Reading the domains the token can see in Cloudflare, read-only …",
        "",
        "  Nothing is written until that is ok.",
    ];
    page(&top, WORKING_BAR)
}

fn listing_page(domains: &[&str]) -> String {
    let rule = rule();
    let listed: Vec<String> = domains.iter().map(|name| format!("    {name}")).collect();
    let mut top = vec![
        HEADER,
        &rule,
        "  Domains kept in 1Password (item \"cloudflare\" in vault \"ops\"):",
    ];
    top.extend(listed.iter().map(String::as_str));
    top.extend([
        "",
        "  The API token is kept there too and is not shown.",
        "  To change either, delete the item in 1Password and press c again.",
    ]);
    page(&top, BACK_BAR)
}

#[test]
fn c_on_home_opens_the_page_for_what_the_item_says() {
    let rule = rule();
    let unusable = [
        HEADER,
        &rule,
        "  The item \"cloudflare\" in vault \"ops\" cannot be used: it names no domain",
    ];
    let table = [
        ("no item", Cloudflare::NotSet, asking_page("", &[])),
        (
            "an item",
            Cloudflare::Domains(zones(&["example.test", "other.test"])),
            listing_page(&["example.test", "other.test"]),
        ),
        (
            "an item that cannot be used",
            Cloudflare::Unreadable("it names no domain".to_owned()),
            page(&unusable, BACK_BAR),
        ),
    ];
    for (case, cloudflare, want) in table {
        let mut screen = on_home(Cloudflare::NotSet);
        screen.key(press('c'));

        screen.on(Msg::CloudflareRead(cloudflare));

        assert_eq!(text(&screen), want, "{case}");
    }
}

#[test]
fn a_key_that_leaves_the_page_goes_back_to_home() {
    let table = [
        ("esc on the list", listing(), KeyCode::Esc),
        ("enter on the list", listing(), KeyCode::Enter),
        ("esc on the fields", asking(), KeyCode::Esc),
        ("esc while the item is read", reading(), KeyCode::Esc),
        ("esc after the item was kept", made(), KeyCode::Esc),
        ("enter after the item was kept", made(), KeyCode::Enter),
        ("enter after the item was found", found(), KeyCode::Enter),
    ];
    for (case, mut screen, code) in table {
        let step = screen.key(key(code));

        assert!(is_stay(step), "{case}");
        assert!(text(&screen).starts_with(home::HEADER), "{case}");
    }
}

#[test]
fn c_reads_the_item_again_and_shows_that_it_does_until_the_answer() {
    let mut screen = on_home(Cloudflare::Domains(zones(&["example.test"])));

    let step = screen.key(press('c'));

    assert!(matches!(step, Step::ReadCloudflare));
    let rule = rule();
    let reading = [HEADER, &rule, "  Reading the item from 1Password …"];
    assert_eq!(text(&screen), page(&reading, "Esc back"));
}

#[test]
fn the_add_form_offers_what_the_last_read_of_the_item_found() {
    let hint = "  Public        [ ]  off  (set up Cloudflare: c on Home)";
    let table = [
        (
            "an item made since",
            Cloudflare::NotSet,
            Cloudflare::Domains(zones(&["example.test"])),
            false,
        ),
        (
            "an item deleted since",
            Cloudflare::Domains(zones(&["example.test"])),
            Cloudflare::NotSet,
            true,
        ),
    ];
    for (case, before, read, offers_setup) in table {
        let mut screen = Screen::new(Home::default());
        screen.on(Msg::Unlocked(Ok(Some(Home {
            cloudflare: before,
            ..home_of(&[tally()])
        }))));
        screen.key(press('c'));
        screen.on(Msg::CloudflareRead(read));
        screen.key(key(KeyCode::Esc));

        screen.key(press('a'));

        assert_eq!(rows(&screen, 80, 24)[5] == hint, offers_setup, "{case}");
    }
}

#[test]
fn a_public_add_refused_for_want_of_cloudflare_is_the_forms_error_and_opens_no_page() {
    let mut screen = public_lantern();
    assert!(matches!(
        screen.key(key(KeyCode::Enter)),
        Step::PlanServer(_)
    ));

    screen.on(Msg::ServerPlanned(Err(Error::failure(REFUSAL))));

    let shown = text(&screen);
    assert!(shown.contains("The plan could not be made: Cloudflare is not set up"));
    assert!(!shown.contains(HEADER));
}

#[test]
fn the_token_is_typed_as_dots_and_backspace_takes_one_off() {
    let mut screen = asking();
    type_text(&mut screen, "abcd");

    screen.key(key(KeyCode::Backspace));

    assert_eq!(text(&screen), asking_page("•••", &[]));
}

#[test]
fn enter_on_a_wrong_token_says_why_under_the_field_and_starts_nothing() {
    let why = "a token must be one or more of A-Za-z0-9._=+/-";
    let table = [("no token", ""), ("a token with a space", "cf_TOKEN 0123")];
    for (case, token) in table {
        let mut screen = asking();
        type_text(&mut screen, token);

        let step = screen.key(key(KeyCode::Enter));

        assert!(is_stay(step), "{case}");
        let shown = rows(&screen, 80, 24);
        assert_eq!(shown[10], format!("  {why}"), "{case}");
        assert!(!text(&screen).contains("Reading the domains"), "{case}");
    }
}

#[test]
fn a_good_answer_starts_one_check_and_until_it_ends_only_ctrl_c_is_heard() {
    let (mut screen, step) = submitted();

    assert!(matches!(step, Step::KeepCloudflare(_)));
    let want = checking_page();
    assert_eq!(text(&screen), want);
    for pressed in [
        press('x'),
        press('q'),
        key(KeyCode::Tab),
        key(KeyCode::Backspace),
        key(KeyCode::Enter),
        key(KeyCode::Esc),
    ] {
        assert!(is_stay(screen.key(pressed)));
        assert_eq!(text(&screen), want);
    }
}

#[test]
fn a_quit_is_told_what_it_waits_for_and_not_after_it() {
    let mut keeping = checking();
    keeping.on(ok_check());
    let table = [
        ("checking", checking(), Some("the Cloudflare check")),
        (
            "keeping",
            keeping,
            Some("the writing of the Cloudflare item to 1Password"),
        ),
        ("asking again after a failed check", failed(), None),
    ];
    for (case, screen, waits_for) in table {
        assert_eq!(screen.working(), waits_for, "{case}");
    }
}

#[test]
fn a_check_that_passes_shows_that_the_credential_is_being_kept() {
    let mut screen = checking();

    screen.on(ok_check());

    let shown = rows(&screen, 80, 24);
    assert_eq!(shown[3], OK_LINE);
    assert_eq!(
        shown[5],
        "  Keeping it in 1Password: item \"cloudflare\" in vault \"ops\" …"
    );
    assert_eq!(shown[23], format!("  {WORKING_BAR}"));
}

#[test]
#[rustfmt::skip]
fn a_kept_or_found_item_is_told_and_waits_for_a_key_to_go_back() {
    let table = [
        ("made", made(), 5, "  Kept in 1Password: item \"cloudflare\" in vault \"ops\"."),
        ("already there", found(), 2, "  The item \"cloudflare\" is already in vault \"ops\": drydock uses it, and the"),
    ];
    for (case, screen, at, line) in table {
        let shown = rows(&screen, 80, 24);

        assert_eq!((shown[at].as_str(), shown[23].as_str()), (line, format!("  {BACK_BAR}").as_str()), "{case}");
    }
}

#[test]
fn a_failed_check_returns_to_the_fields_as_typed_with_its_line_and_nothing_written() {
    let screen = failed();

    let below = [
        CHECKING,
        "   Cloudflare     ✗ Cloudflare refused the token",
        "",
        NOT_WRITTEN,
    ];
    assert_eq!(text(&screen), asking_page(DOTS, &below));
}

#[test]
fn an_item_that_cannot_be_made_returns_to_the_fields_with_why() {
    let mut screen = checking();
    screen.on(ok_check());

    screen.on(Msg::CloudflareKept(Err(Error::failure(
        "1Password is down",
    ))));

    let below = ["  The Cloudflare credential was not kept: 1Password is down"];
    assert_eq!(text(&screen), asking_page(DOTS, &below));
}

#[test]
fn the_token_is_in_no_page_of_the_flow_and_not_in_what_the_step_says_of_itself() {
    let (mut screen, step) = submitted();
    let mut seen = vec![format!("{step:?}"), text(&screen)];
    for msg in [
        ok_check(),
        Msg::CloudflareKept(Ok(Outcome::Made(zones(&["example.test"])))),
    ] {
        screen.on(msg);
        seen.push(text(&screen));
    }
    seen.push(text(&failed()));
    seen.push(text(&asked()));

    for shown in seen {
        assert!(!shown.contains(TOKEN), "{shown}");
    }
}

#[test]
fn a_message_that_comes_after_the_end_of_a_submission_changes_nothing() {
    let table = [
        ("a failed check", failed()),
        ("a kept item", made()),
        ("an item found", found()),
    ];
    for (case, mut screen) in table {
        let before = text(&screen);

        screen.on(Msg::CloudflareKept(Ok(Outcome::Made(Vec::new()))));
        screen.on(ok_check());

        assert_eq!(text(&screen), before, "{case}");
    }
}

#[test]
fn ctrl_c_quits_from_every_state_of_the_page() {
    let mut keeping = checking();
    keeping.on(ok_check());
    let table = [
        ("listing", listing()),
        ("asking", asking()),
        ("checking", checking()),
        ("keeping", keeping),
        ("asking again after a failed check", failed()),
        ("kept", made()),
        ("found", found()),
    ];
    for (case, mut screen) in table {
        assert!(is_quit(screen.key(ctrl('c'))), "{case}");
    }
}

#[test]
fn esc_and_enter_do_nothing_while_the_worker_works() {
    let mut keeping = checking();
    keeping.on(ok_check());
    for (case, mut screen) in [("checking", checking()), ("keeping", keeping)] {
        let before = text(&screen);

        for code in [KeyCode::Esc, KeyCode::Enter] {
            assert!(is_stay(screen.key(key(code))), "{case}");
        }

        assert_eq!(text(&screen), before, "{case}");
    }
}

#[test]
fn a_failed_check_line_does_not_end_the_check_before_the_worker_says_it_ended() {
    let mut screen = checking();

    screen.on(failed_check());

    assert_eq!(text(&screen), checking_page());
    assert!(is_stay(screen.key(key(KeyCode::Enter))));
    assert_eq!(screen.working(), Some("the Cloudflare check"));
}

#[test]
fn a_key_takes_the_last_check_line_and_the_last_error_off_the_page() {
    let mut not_kept = checking();
    not_kept.on(ok_check());
    not_kept.on(Msg::CloudflareKept(Err(Error::failure(
        "1Password is down",
    ))));
    let mut refused = asking();
    refused.key(key(KeyCode::Enter));
    let table = [
        ("a failed check", failed(), DOTS),
        ("an item that was not kept", not_kept, DOTS),
        ("a refused token", refused, ""),
    ];
    for (case, mut screen, typed) in table {
        type_text(&mut screen, "a");

        assert_eq!(
            text(&screen),
            asking_page(&format!("{typed}•"), &[]),
            "{case}"
        );
    }
}
