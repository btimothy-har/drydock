use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drydock::screen::{Home, Msg, Screen, ServerRow, Step};
use drydock_core::error::Error;

use super::home::BAR_WITH_ROWS;
use super::*;

const BAR: &str = "Tab next field   Ctrl-s create   Esc quit";
const HEADER: &str = " drydock ─ first start";
const BOOM: &str = "op item create failed: [ERROR] boom";

// The first-start form with four fields typed, the focus on the last of them.
fn typed() -> Screen {
    let mut screen = unlock();
    missing(&mut screen);
    for value in ["vk1", "orchard-net", "tsid", "tss"] {
        type_text(&mut screen, value);
        screen.key(key(KeyCode::Tab));
    }
    screen.key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::NONE));
    screen
}

// The screen after Ctrl-s, with the creation under way.
fn creating() -> Screen {
    let mut screen = typed();
    assert!(matches!(screen.key(ctrl('s')), Step::Create(_)));
    screen
}

#[test]
fn only_the_creating_page_says_a_quit_waits_for_the_first_settings() {
    let mut screen = typed();
    let before = screen.working();

    assert!(matches!(screen.key(ctrl('s')), Step::Create(_)));
    let during = screen.working();
    failed_creation(&mut screen, BOOM);

    assert_eq!(
        (before, during, screen.working()),
        (None, Some("the first start"), None)
    );
}

fn failed_creation(screen: &mut Screen, message: &str) {
    screen.on(Msg::Created(Err(Error::failure(message))));
}

fn form_page(row8: &str, failure: &[&str]) -> String {
    let rule = rule();
    let mut top = vec![
        HEADER,
        &rule,
        "  Not set up in vault \"ops\". Paste the values below.",
        "",
        "  Vultr API key             •••",
        "  Vultr private network     orchard-net",
        "  Tailscale client id       tsid",
        row8,
        "  Cloudflare API token      (optional: for public addresses)",
    ];
    if !failure.is_empty() {
        top.push("");
        top.extend(failure);
    }
    page(&top, BAR)
}

// The first-start form as typed, with the failure of `BOOM` below it.
fn failed_form_page() -> String {
    form_page(
        "  Tailscale client secret   •••_",
        &["  The first start stopped: op item create failed: [ERROR] boom"],
    )
}

#[test]
fn a_failed_creation_returns_to_the_form_as_typed_with_the_failure_below_it() {
    let mut screen = creating();

    failed_creation(&mut screen, BOOM);

    assert_eq!(text(&screen), failed_form_page());
}

#[test]
fn a_failure_longer_than_a_row_is_wrapped_at_76_characters() {
    let mut screen = creating();

    failed_creation(&mut screen, &["word"; 20].join(" "));

    let shown = rows(&screen, 80, 24);
    assert_eq!(
        shown[10],
        "  The first start stopped: word word word word word word word word word word"
    );
    assert_eq!(shown[11], format!("  {}", ["word"; 10].join(" ")));
}

#[test]
fn while_the_credentials_are_checked_the_page_shows_no_value_and_hears_only_ctrl_c() {
    let mut screen = creating();
    let rule = rule();
    let want = page(
        &[
            HEADER,
            &rule,
            "  Checking each credential, read-only …",
            "",
            "  Nothing is written until every check is ok.",
        ],
        "Ctrl-c quit",
    );
    assert_eq!(text(&screen), want);

    for pressed in [
        press('x'),
        press('q'),
        key(KeyCode::Tab),
        key(KeyCode::BackTab),
        key(KeyCode::Backspace),
        key(KeyCode::Esc),
        ctrl('s'),
    ] {
        assert!(is_stay(screen.key(pressed)));
        assert_eq!(text(&screen), want);
    }
    assert!(is_quit(screen.key(ctrl('c'))));

    failed_creation(&mut screen, BOOM);
    assert_eq!(text(&screen), failed_form_page());
}

#[test]
fn a_made_item_leads_to_the_home_the_creation_read_from_the_store() {
    let mut screen = creating();
    let home = Home {
        vault: "second".to_owned(),
        servers: vec![ServerRow {
            name: "orchard-01".to_owned(),
            address: "sgp vc2-1c-2gb".to_owned(),
            profiles: profiles(&["base", "private"]),
            state: "not checked".to_owned(),
            apps: Vec::new(),
            ..ServerRow::default()
        }],
        note: None,
        defaults: None,
        ..Home::default()
    };

    screen.on(Msg::Created(Ok(home)));

    let shown = rows(&screen, 80, 24);
    assert!(shown[0].ends_with("vault second"), "{}", shown[0]);
    assert!(shown[3].contains("orchard-01"), "{}", shown[3]);
    assert_eq!(shown[22], rule());
    assert_eq!(shown[23], format!("  {BAR_WITH_ROWS}"));
}

#[test]
fn the_first_key_after_a_failure_clears_it_and_ctrl_s_tries_again_with_what_is_in_the_form() {
    let mut screen = creating();
    failed_creation(&mut screen, BOOM);

    screen.key(press('x'));

    assert_eq!(
        text(&screen),
        form_page("  Tailscale client secret   ••••_", &[])
    );
    let Step::Create(first) = screen.key(ctrl('s')) else {
        panic!("expected a create");
    };
    assert_eq!(reveal(&first.tailscale_client_secret), "tssx");
    assert_eq!(reveal(&first.vultr_api_key), "vk1");
    assert_eq!(
        (
            first.vultr_network.as_str(),
            first.tailscale_client_id.as_str()
        ),
        ("orchard-net", "tsid")
    );
    assert_eq!(text(&screen), text(&creating()));
}

#[test]
fn an_answer_nobody_asked_for_changes_nothing_and_the_unlock_messages_are_not_heard_while_creating()
{
    let mut failed = unlock();
    failed.on(Msg::Unlocked(Err(Error::failure("no account"))));
    let mut form = unlock();
    missing(&mut form);
    let mut home = unlock();
    found(&mut home);
    let mut idle = unlock();
    let mut making = creating();
    for screen in [&mut idle, &mut failed, &mut form, &mut home] {
        let before = text(screen);
        screen.on(Msg::Created(Ok(Home::default())));
        screen.on(Msg::Created(Err(Error::failure("late"))));
        assert_eq!(text(screen), before);
    }
    let before = text(&making);

    making.on(waiting(5.0));
    making.on(Msg::Unlocked(Ok(Some(Home::default()))));
    making.on(Msg::Unlocked(Err(Error::failure("late"))));

    assert_eq!(text(&making), before);
}

#[test]
fn after_a_first_start_the_agent_file_is_offered_over_home_too() {
    let home = super::support::Scratch::new();
    let mut screen = creating();
    screen.on(Msg::Created(Ok(Home::default())));

    screen.on(super::agent::agent_file(&home.0));

    assert_eq!(text(&screen), super::agent::made_page());
}
