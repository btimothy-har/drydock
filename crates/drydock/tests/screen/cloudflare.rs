//! The Cloudflare row of the Cloud tab and the page Enter opens on it: what the row says of the
//! token, what Cloudflare says of it when the item is kept, else the token field, what the page
//! shows while the credential is checked and kept, and where each way out leads; and the domains
//! the add form offers as Cloudflare answers it.

use crossterm::event::KeyCode;
use drydock::cloudflare::Outcome;
use drydock::engine::Action;
use drydock::screen::{Cloudflare, Home, Msg, Screen, Selected, Step};
use drydock::vendor::Check;
use drydock_core::error::Error;
use drydock_core::types::Zone;

use super::apps::{filled, form_with, home_of, public_lantern, tally};
use super::home;
use super::*;

const REFUSAL: &str = "Cloudflare is not set up: there is no item \"cloudflare\" in vault \"ops\". Set it up on the drydock screen, in a terminal (Enter on the Cloudflare row); nothing was asked or written.";
const TOKEN: &str = "cf_TOKEN-0123.abc";
const DOTS: &str = "•••••••••••••••••";
const HEADER: &str = " drydock ─ Cloudflare";
const ASKING_BAR: &str = "Enter continue   Esc back";
const BACK_BAR: &str = "Enter or Esc back to Cloud";
const WORKING_BAR: &str = "Ctrl-c quit";
const CHECKING: &str = "  Checking each credential, read-only:";
const OK_LINE: &str = "   Cloudflare     ok   token valid; 1 domain found: example.test";
const NOT_WRITTEN: &str = "  Nothing was written to 1Password. Fix what failed, then press Enter.";
const STORED: &str = "  Cloudflare API token is stored in 1Password.";
const ASKING_ROW: &str = "  Public        [ ]  off  (asking Cloudflare for the domains …)";
const REFUSED: &str = "Cloudflare refused the token or did not answer: check that it is an active API token with zone read, and that this Mac is online";

pub(super) fn zones(names: &[&str]) -> Vec<Zone> {
    names
        .iter()
        .map(|name| Zone::try_from((*name).to_owned()).unwrap())
        .collect()
}

// Home as the unlock read it.
fn on_home() -> Screen {
    let mut screen = Screen::new(Home::default());
    screen.on(Msg::Unlocked(Ok(Some(Home {
        vault: VAULT.to_owned(),
        ..Home::default()
    }))));
    screen
}

// Home with orchard and its app tally, the mark on orchard.
fn on_orchard() -> Screen {
    let mut screen = Screen::new(Home::default());
    screen.on(Msg::Unlocked(Ok(Some(home_of(&[tally()])))));
    screen
}

// Enter on the Cloudflare row, from any row of a Home of a few rows.
fn enter_on_the_cloudflare_row(screen: &mut Screen) -> Step {
    for _ in 0..5 {
        screen.key(key(KeyCode::Down));
    }
    screen.key(key(KeyCode::Enter))
}

// The page Enter opens, once Cloudflare has answered.
fn opened(answer: Cloudflare) -> Screen {
    let mut screen = on_home();
    enter_on_the_cloudflare_row(&mut screen);
    screen.on(Msg::CloudflareRead {
        fresh: true,
        answer,
    });
    screen
}

// The page of an item that is not set up.
fn asking() -> Screen {
    opened(Cloudflare::NotSet)
}

// The page of an item that is kept.
fn listing() -> Screen {
    opened(Cloudflare::Domains(zones(&["example.test", "other.test"])))
}

// The page of an item that is kept, when Cloudflare gave no domains.
fn silent() -> Screen {
    opened(Cloudflare::Refused(REFUSED.to_owned()))
}

// The page of an item that is there and cannot be used.
fn unusable() -> Screen {
    opened(Cloudflare::Unreadable("it has no token".to_owned()))
}

// The page while Cloudflare is asked.
fn reading() -> Screen {
    let mut screen = on_home();
    enter_on_the_cloudflare_row(&mut screen);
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
    screen.on(Msg::CloudflareKept(Ok(Outcome::Made)));
    screen
}

fn found() -> Screen {
    let mut screen = checking();
    screen.on(Msg::CloudflareKept(Ok(Outcome::AlreadyThere)));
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
        "  keeps the token in 1Password as item \"cloudflare\" in vault \"ops\".",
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
    let mut top = vec![HEADER, &rule, "  Domains the token sees in Cloudflare:"];
    top.extend(listed.iter().map(String::as_str));
    top.extend(["", STORED]);
    page(&top, BACK_BAR)
}

#[test]
fn enter_on_the_cloudflare_row_shows_what_cloudflare_says_of_the_token() {
    let rule = rule();
    let unusable_page = [
        HEADER,
        &rule,
        "  The item \"cloudflare\" in vault \"ops\" cannot be used: it has no token",
    ];
    let silent_page = [
        HEADER,
        &rule,
        "  Cloudflare gave no domains:",
        "  Cloudflare refused the token or did not answer: check that it is an active",
        "  API token with zone read, and that this Mac is online",
        "",
        STORED,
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
            Cloudflare::Unreadable("it has no token".to_owned()),
            page(&unusable_page, BACK_BAR),
        ),
        (
            "an item and no domains",
            Cloudflare::Refused(REFUSED.to_owned()),
            page(&silent_page, BACK_BAR),
        ),
    ];
    for (case, cloudflare, want) in table {
        let mut screen = on_home();
        enter_on_the_cloudflare_row(&mut screen);

        screen.on(Msg::CloudflareRead {
            fresh: true,
            answer: cloudflare,
        });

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
        (
            "esc when Cloudflare gave no domains",
            silent(),
            KeyCode::Esc,
        ),
        (
            "enter on an item that cannot be used",
            unusable(),
            KeyCode::Enter,
        ),
        ("esc after the item was kept", made(), KeyCode::Esc),
        ("enter after the item was kept", made(), KeyCode::Enter),
        ("enter after the item was found", found(), KeyCode::Enter),
    ];
    for (case, mut screen, code) in table {
        let step = screen.key(key(code));

        assert!(is_stay(step), "{case}");
        assert!(text(&screen).starts_with(home::HEADER), "{case}");
        assert_eq!(screen.selected(), Some(Selected::Cloudflare), "{case}");
    }
}

#[test]
fn the_cloudflare_row_says_the_vault_holds_the_token_only_once_it_was_kept() {
    let mut not_kept = checking();
    not_kept.on(ok_check());
    not_kept.on(Msg::CloudflareKept(Err(Error::failure(
        "1Password is down",
    ))));
    // (case, the page, the row once Esc is back on Home)
    let table = [
        ("made", made(), "token in 1Password"),
        ("found", found(), "token in 1Password"),
        ("the check failed", failed(), "no token"),
        ("not kept", not_kept, "no token"),
    ];
    for (case, mut screen, state) in table {
        screen.key(key(KeyCode::Esc));

        assert_eq!(
            rows(&screen, 80, 24)[8],
            format!("> CLOUDFLARE        {state}"),
            "{case}"
        );
    }
}

#[test]
fn enter_on_the_cloudflare_row_asks_cloudflare_itself_and_shows_that_it_does_until_it_comes() {
    let mut screen = on_home();

    let step = enter_on_the_cloudflare_row(&mut screen);

    assert!(matches!(step, Step::ReadCloudflare { fresh: true }));
    let rule = rule();
    let reading = [
        HEADER,
        &rule,
        "  Reading the item from 1Password and the domains from Cloudflare …",
    ];
    assert_eq!(text(&screen), page(&reading, "Esc back"));
}

#[test]
fn a_opens_the_add_form_at_once_and_asks_for_the_domains_cloudflare_said_lately() {
    let mut screen = on_orchard();

    let step = screen.key(press('a'));

    assert!(matches!(step, Step::ReadCloudflare { fresh: false }));
    let shown = rows(&screen, 80, 24);
    assert_eq!(shown[0], header(" drydock ─ add app", "orchard"));
    assert_eq!(shown[5], ASKING_ROW);
}

#[test]
fn the_answer_of_cloudflare_is_what_the_public_row_then_says() {
    let unreadable = Cloudflare::Unreadable("it has no token".to_owned());
    let table = [
        (
            "domains",
            Cloudflare::Domains(zones(&["example.test"])),
            "[ ]  off",
        ),
        (
            "no item",
            Cloudflare::NotSet,
            "[ ]  off  (set up Cloudflare: Enter on its row in Cloud)",
        ),
        (
            "an item that cannot be used",
            unreadable,
            "[ ]  off  (the item \"cloudflare\" cannot be used: see Cloud)",
        ),
        (
            "no domains",
            Cloudflare::Refused(REFUSED.to_owned()),
            "[ ]  off  (no domains from Cloudflare)",
        ),
    ];
    for (case, answer, shown) in table {
        let mut screen = on_orchard();
        screen.key(press('a'));

        screen.on(Msg::CloudflareRead {
            fresh: false,
            answer,
        });

        let public = format!("  Public        {shown}");
        assert_eq!(rows(&screen, 80, 24)[5], public, "{case}");
    }
}

#[test]
fn why_there_are_no_domains_is_given_in_full_under_the_fields_and_after_a_refused_field() {
    let reason = [
        "  Cloudflare refused the token or did not answer: check that it is an active",
        "  API token with zone read, and that this Mac is online",
    ];
    let refusal = "  Give the port the app listens on";
    let refused = || Cloudflare::Refused(REFUSED.to_owned());
    let table = [
        (
            "on its own",
            refused(),
            false,
            vec!["", reason[0], reason[1]],
        ),
        (
            "after a refused field",
            refused(),
            true,
            vec!["", refusal, "", reason[0], reason[1]],
        ),
        (
            "an item that cannot be used",
            Cloudflare::Unreadable("it has no token".to_owned()),
            false,
            vec!["", "  it has no token"],
        ),
    ];
    for (case, answer, refused, below) in table {
        let mut screen = filled("loom", Some(""));
        screen.on(Msg::CloudflareRead {
            fresh: false,
            answer,
        });
        if refused {
            screen.key(key(KeyCode::Enter));
        }

        let shown = rows(&screen, 80, 24);

        assert_eq!(shown[6..6 + below.len()], below[..], "{case}");
    }
}

#[test]
fn private_and_enter_work_whatever_cloudflare_has_said_or_not_yet() {
    let table = [
        ("nothing yet", None),
        ("no item", Some(Cloudflare::NotSet)),
        (
            "an item that cannot be used",
            Some(Cloudflare::Unreadable("it has no token".to_owned())),
        ),
        ("no domains", Some(Cloudflare::Refused(REFUSED.to_owned()))),
    ];
    for (case, answer) in table {
        let mut screen = on_orchard();
        screen.key(press('a'));
        if let Some(answer) = answer {
            screen.on(Msg::CloudflareRead {
                fresh: false,
                answer,
            });
        }
        type_text(&mut screen, "loom");
        screen.key(key(KeyCode::Tab));
        screen.key(key(KeyCode::Tab));
        screen.key(press(' '));

        let step = screen.key(key(KeyCode::Enter));

        let Step::PlanServer(Action::AddApp {
            private, public, ..
        }) = step
        else {
            panic!("{case}: {step:?}");
        };
        assert_eq!((private, public), (None, None), "{case}");
    }
}

#[test]
fn an_answer_that_comes_after_the_person_typed_loses_nothing() {
    let mut screen = on_orchard();
    screen.key(press('a'));
    type_text(&mut screen, "loom");
    screen.key(key(KeyCode::Tab));
    type_text(&mut screen, "1");
    let before = rows(&screen, 80, 24);

    screen.on(Msg::CloudflareRead {
        fresh: false,
        answer: Cloudflare::Domains(zones(&["example.test"])),
    });

    let after = rows(&screen, 80, 24);
    assert_eq!(after[..5], before[..5]);
    assert_eq!(after[5], "  Public        [ ]  off");
}

#[test]
fn an_answer_that_comes_while_the_plan_is_made_is_on_the_form_the_refusal_returns_to() {
    let mut screen = on_orchard();
    screen.key(press('a'));
    type_text(&mut screen, "loom");
    assert!(matches!(
        screen.key(key(KeyCode::Enter)),
        Step::PlanServer(_)
    ));
    screen.on(Msg::CloudflareRead {
        fresh: false,
        answer: Cloudflare::Domains(zones(&["example.test"])),
    });

    screen.on(Msg::ServerPlanned(Err(Error::failure("no plan today"))));

    assert_eq!(rows(&screen, 80, 24)[5], "  Public        [ ]  off");
}

#[test]
fn a_second_answer_does_not_change_the_domains_already_offered() {
    let mut screen = form_with(&["example.test"]);
    screen.on(Msg::CloudflareRead {
        fresh: false,
        answer: Cloudflare::Domains(zones(&["other.test"])),
    });
    for _ in 0..3 {
        screen.key(key(KeyCode::Tab));
    }

    screen.key(press(' '));

    assert_eq!(
        rows(&screen, 80, 24)[5],
        "  Public        [x]  <app>.example.test"
    );
}

#[test]
fn an_answer_that_comes_to_a_page_that_did_not_ask_changes_nothing() {
    let mut new_server = on_home();
    new_server.key(press('n'));
    let table = [
        ("the new server form", new_server),
        ("the token field", asking()),
    ];
    for (case, mut screen) in table {
        let before = text(&screen);

        screen.on(Msg::CloudflareRead {
            fresh: false,
            answer: Cloudflare::Domains(zones(&["example.test"])),
        });

        assert_eq!(text(&screen), before, "{case}");
    }
}

#[test]
fn the_page_waits_for_the_answer_of_cloudflare_itself_and_not_for_one_the_add_form_asked_for() {
    let mut screen = on_orchard();
    screen.key(press('a'));
    screen.key(key(KeyCode::Esc));
    enter_on_the_cloudflare_row(&mut screen);
    let answer = || Cloudflare::Domains(zones(&["example.test"]));

    screen.on(Msg::CloudflareRead {
        fresh: false,
        answer: answer(),
    });
    let waiting = text(&screen);
    screen.on(Msg::CloudflareRead {
        fresh: true,
        answer: answer(),
    });

    assert!(waiting.contains("Reading the item from 1Password"));
    assert!(text(&screen).contains("Domains the token sees in Cloudflare:"));
}

#[test]
fn an_answer_to_the_page_that_comes_after_esc_is_not_kept_for_the_next_add_form() {
    let mut screen = on_orchard();
    enter_on_the_cloudflare_row(&mut screen);
    screen.key(key(KeyCode::Esc));
    for _ in 0..5 {
        screen.key(key(KeyCode::Up));
    }
    screen.on(Msg::CloudflareRead {
        fresh: false,
        answer: Cloudflare::Domains(zones(&["example.test"])),
    });

    screen.key(press('a'));

    assert_eq!(rows(&screen, 80, 24)[5], ASKING_ROW);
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
        assert_eq!(shown[9], format!("  {why}"), "{case}");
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
    for msg in [ok_check(), Msg::CloudflareKept(Ok(Outcome::Made))] {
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
        ("listing", listing()),
        ("no answer", silent()),
        ("an item that cannot be used", unusable()),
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
