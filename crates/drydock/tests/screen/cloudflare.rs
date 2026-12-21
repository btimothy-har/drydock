//! The page that asks for the Cloudflare credential when an add with a public name is refused
//! because Cloudflare is not set up: when it opens, its fields, what it shows while the credential
//! is checked and kept, and where each way out leads.

use crossterm::event::KeyCode;
use drydock::cloudflare::Outcome;
use drydock::engine::event::Ending;
use drydock::screen::{Msg, Screen, Step};
use drydock::vendor::Check;
use drydock_core::error::Error;

use super::apps::{add, add_plan, filled, home_of, ran};
use super::home;
use super::*;

const REFUSAL: &str = "Cloudflare is not set up: there is no item \"cloudflare\" in vault \"ops\". Add the public address on the drydock screen, in a terminal; nothing was asked or written.";
const TOKEN: &str = "cf_TOKEN-0123.abc";
const DOTS: &str = "•••••••••••••••••";
const HINT: &str = "(like example.test, apart by spaces or commas)";
const HEADER: &str = " drydock ─ add \"lantern\"";
const ASKING_BAR: &str = "Enter continue   Esc cancel (the app can be added private only)";
const WORKING_BAR: &str = "Ctrl-c quit";
const CHECKING: &str = "  Checking each credential, read-only:";
const OK_LINE: &str = "   Cloudflare     ok   token valid; 1 domain in your account";
const NOT_WRITTEN: &str = "  Nothing was written to 1Password. Fix what failed, then press Enter.";

fn lantern() -> drydock::engine::Action {
    add("lantern", None, None, Some("lantern.example.test"))
}

// The add form of a public app, Enter pressed and the engine's refusal heard.
fn refused() -> Screen {
    let mut screen = filled("lantern", None, "", "lantern.example.test");
    assert!(matches!(
        screen.key(key(KeyCode::Enter)),
        Step::PlanServer(_)
    ));
    screen.on(Msg::ServerPlanned(Err(Error::failure(REFUSAL))));
    screen
}

// The page with the token typed and the domains typed, Enter on the last field not yet pressed.
fn asked(domains: &str) -> Screen {
    let mut screen = refused();
    type_text(&mut screen, TOKEN);
    screen.key(key(KeyCode::Enter));
    type_text(&mut screen, domains);
    screen
}

fn submitted() -> (Screen, Step) {
    let mut screen = asked("example.test");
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
        outcome: Ok("token valid; 1 domain in your account".to_owned()),
    })
}

fn failed_check() -> Msg {
    Msg::CloudflareChecked(Check {
        what: "Cloudflare",
        outcome: Err("Cloudflare refused the token".to_owned()),
    })
}

// `token` and `domains` are the two cells as drawn; `below` is what follows a blank row.
fn asking_page(token: &str, domains: &str, below: &[&str]) -> String {
    let rule = rule();
    let token = format!("  Cloudflare API token      {token}");
    let domains = format!("  Domains                   {domains}");
    let mut top = vec![
        HEADER,
        &rule,
        "  Cloudflare is not set up, and lantern.example.test needs it.",
        "",
        "  drydock checks the token against each domain, read-only, then keeps it in",
        "  1Password as item \"cloudflare\" in vault \"ops\".",
        "",
        &token,
        &domains,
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
        "  Checking the token against each domain, read-only …",
        "",
        "  Nothing is written until the check is ok.",
    ];
    page(&top, WORKING_BAR)
}

#[test]
fn a_public_add_refused_for_want_of_cloudflare_opens_the_page_over_its_form() {
    let screen = refused();

    assert_eq!(text(&screen), asking_page("_", HINT, &[]));
}

#[test]
fn esc_gives_the_form_back_with_what_was_typed_and_says_the_app_can_be_added_private_only() {
    let mut screen = asked("example.test");

    let step = screen.key(key(KeyCode::Esc));

    assert!(is_stay(step));
    let shown = rows(&screen, 80, 24);
    assert_eq!(shown[0], " drydock ─ add app to \"orchard\"");
    assert_eq!(shown[2], "  App name      lantern");
    assert_eq!(shown[5], "  Public name   lantern.example.test_");
    assert_eq!(
        shown[7],
        "  Cloudflare is not set up: clear the public name to add the app private only"
    );
}

// Enter pressed on the form of `screen`, the plan asked for and not yet heard.
fn entered(mut screen: Screen) -> Screen {
    screen.key(key(KeyCode::Enter));
    screen
}

// Home with one app under the mark's server, `keys` pressed: `x` or `D` asks for a plan.
fn home_pressed(keys: &str) -> Screen {
    let tally = home::app("tally", "private", 18080);
    let mut screen = home::home(vec![home::server("orchard", "ok", vec![tally])]);
    for letter in keys.chars() {
        screen.key(press(letter));
    }
    screen
}

#[test]
fn a_refusal_in_the_words_of_cloudflare_opens_no_page_unless_a_public_add_was_asked() {
    let words = Error::failure(REFUSAL);
    let address =
        Error::failure("lantern.example.test needs Cloudflare, which is not set up: no item");
    let table = [
        (
            "a private add",
            entered(filled("loom", None, "loom", "")),
            words.clone(),
        ),
        ("a removal", home_pressed("jx"), words.clone()),
        ("a destroy", home_pressed("D"), words),
        (
            "a public add refused for its address",
            entered(filled("lantern", None, "", "lantern.example.test")),
            address,
        ),
    ];
    for (case, mut screen, error) in table {
        screen.on(Msg::ServerPlanned(Err(error)));

        let shown = text(&screen);
        assert!(shown.contains("The plan could not be made: "), "{case}");
        assert!(!shown.contains(ASKING_BAR), "{case}");
    }
}

#[test]
fn a_replan_after_a_stopped_run_that_is_refused_opens_the_page_too() {
    let mut screen = entered(filled("lantern", None, "", "lantern.example.test"));
    screen.on(Msg::ServerPlanned(Ok(add_plan())));
    screen.key(press('y'));
    let home = Home {
        vault: VAULT.to_owned(),
        ..home_of(&[])
    };
    ran(&mut screen, 1, Ending::Stopped, home);
    assert!(matches!(screen.key(press('r')), Step::PlanServer(_)));

    screen.on(Msg::ServerPlanned(Err(Error::failure(REFUSAL))));

    assert_eq!(text(&screen), asking_page("_", HINT, &[]));
}

#[test]
fn the_token_is_typed_as_dots_the_domains_as_typed_and_backspace_takes_one_off() {
    let mut screen = refused();
    type_text(&mut screen, "abcd");
    screen.key(key(KeyCode::Backspace));
    assert_eq!(text(&screen), asking_page("•••_", HINT, &[]));

    screen.key(key(KeyCode::Tab));
    type_text(&mut screen, "Example.test, b.test");

    assert_eq!(
        text(&screen),
        asking_page("•••", "Example.test, b.test_", &[])
    );
}

#[test]
fn tab_down_up_and_enter_on_the_token_move_to_the_domains() {
    let table = [
        ("tab", KeyCode::Tab),
        ("down", KeyCode::Down),
        ("enter on the token", KeyCode::Enter),
        ("up wraps round", KeyCode::Up),
    ];
    for (case, code) in table {
        let mut screen = refused();

        let step = screen.key(key(code));
        type_text(&mut screen, "z");

        let shown = rows(&screen, 80, 24);
        assert!(is_stay(step), "{case}");
        assert_eq!(shown[8], "  Domains                   z_", "{case}");
        assert_eq!(shown[7], "  Cloudflare API token", "{case}");
    }
}

#[test]
#[rustfmt::skip]
fn enter_on_the_domains_with_a_wrong_answer_says_why_under_the_fields_and_starts_nothing() {
    let table = [
        ("no token", "", "example.test", "a token must be one or more of A-Za-z0-9._=+/-"),
        ("no domain", TOKEN, "", "name at least one domain"),
        ("a word that is not a name", TOKEN, "example.test not_a_name", "domain 2 is not a name like example.test"),
    ];
    for (case, token, domains, why) in table {
        let mut screen = refused();
        type_text(&mut screen, token);
        screen.key(key(KeyCode::Tab));
        type_text(&mut screen, domains);

        let step = screen.key(key(KeyCode::Enter));

        assert!(is_stay(step), "{case}");
        let shown = rows(&screen, 80, 24);
        assert_eq!(shown[10], format!("  {why}"), "{case}");
        assert!(!text(&screen).contains("Checking the token"), "{case}");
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
fn a_kept_or_found_item_waits_for_enter_which_plans_the_add_again() {
    let table = [
        ("made", vec![ok_check(), Msg::CloudflareKept(Ok(Outcome::Made))], 5, "  Kept in 1Password: item \"cloudflare\" in vault \"ops\"."),
        ("already there", vec![Msg::CloudflareKept(Ok(Outcome::AlreadyThere))], 2, "  The item \"cloudflare\" is already in vault \"ops\": drydock uses it, and what"),
    ];
    for (case, heard, at, line) in table {
        let mut screen = checking();
        for msg in heard {
            screen.on(msg);
        }
        let shown = rows(&screen, 80, 24);
        assert_eq!((shown[at].as_str(), shown[23].as_str()), (line, "  Enter continue"), "{case}");

        let step = screen.key(key(KeyCode::Enter));

        let Step::PlanServer(action) = step else {
            panic!("{case}: {step:?}")
        };
        assert_eq!(action, lantern(), "{case}");
        assert!(text(&screen).starts_with(" drydock ─ add \"lantern\" to \"orchard\" ─ plan"), "{case}");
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
    assert_eq!(text(&screen), asking_page(DOTS, "example.test_", &below));
}

#[test]
fn an_item_that_cannot_be_made_returns_to_the_fields_with_why() {
    let mut screen = checking();
    screen.on(ok_check());

    screen.on(Msg::CloudflareKept(Err(Error::failure(
        "1Password is down",
    ))));

    let below = ["  The Cloudflare credential was not kept: 1Password is down"];
    assert_eq!(text(&screen), asking_page(DOTS, "example.test_", &below));
}

#[test]
fn the_token_is_in_no_page_of_the_flow_and_not_in_what_the_step_says_of_itself() {
    let (mut screen, step) = submitted();
    let mut seen = vec![format!("{step:?}"), text(&screen)];
    for msg in [ok_check(), Msg::CloudflareKept(Ok(Outcome::Made))] {
        screen.on(msg);
        seen.push(text(&screen));
    }
    seen.push(text(&failed()));
    seen.push(text(&asked("example.test")));

    for shown in seen {
        assert!(!shown.contains(TOKEN), "{shown}");
    }
}

fn made() -> Screen {
    let mut screen = checking();
    screen.on(ok_check());
    screen.on(Msg::CloudflareKept(Ok(Outcome::Made)));
    screen
}

fn found() -> Screen {
    let mut screen = checking();
    screen.on(Msg::CloudflareKept(Ok(Outcome::AlreadyThere)));
    screen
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

        screen.on(Msg::CloudflareKept(Ok(Outcome::Made)));
        screen.on(ok_check());

        assert_eq!(text(&screen), before, "{case}");
    }
}

#[test]
fn ctrl_c_quits_from_every_state_of_the_page() {
    let mut keeping = checking();
    keeping.on(ok_check());
    let table = [
        ("asking", refused()),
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
fn esc_and_enter_start_no_second_worker_and_leave_no_page_while_it_works_or_after_it_ended() {
    let mut keeping = checking();
    keeping.on(ok_check());
    let table = [
        ("keeping", keeping, vec![KeyCode::Esc, KeyCode::Enter]),
        ("kept", made(), vec![KeyCode::Esc]),
        ("found", found(), vec![KeyCode::Esc]),
    ];
    for (case, mut screen, codes) in table {
        let before = text(&screen);
        for code in codes {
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
    let mut refused_answer = asked("");
    refused_answer.key(key(KeyCode::Enter));
    let table = [
        ("a failed check", failed(), "example.test"),
        ("an item that was not kept", not_kept, "example.test"),
        ("a refused answer", refused_answer, ""),
    ];
    for (case, mut screen, domains) in table {
        type_text(&mut screen, "a");

        let typed = format!("{domains}a_");
        assert_eq!(text(&screen), asking_page(DOTS, &typed, &[]), "{case}");
    }
}
