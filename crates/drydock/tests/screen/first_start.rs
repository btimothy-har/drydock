use crossterm::event::KeyCode;
use drydock::operator::FirstStart;
use drydock::screen::{Screen, Step};

use super::*;

const BAR: &str = "Tab next field   Ctrl-s create   Esc quit";
const REQUIRED: [&str; 4] = [
    "Vultr API key",
    "Vultr private network",
    "Tailscale client id",
    "Tailscale client secret",
];
const INTRO: [&str; 3] = [
    "  No operator item in vault \"ops\". drydock will make it from what you",
    "  paste here, and the settings item with the defaults.",
    "",
];
const HEADER: &str = " drydock ─ first start";

fn first_start() -> Screen {
    let mut screen = unlock();
    missing(&mut screen);
    screen
}

// The five fields filled in order.
fn filled_with(values: [&str; 5]) -> Screen {
    let mut screen = first_start();
    for value in values {
        type_text(&mut screen, value);
        screen.key(key(KeyCode::Tab));
    }
    screen
}

// Every required field filled, the optional one left empty.
fn filled() -> Screen {
    filled_with(["vk1", "orchard-net", "tsid", "tss", ""])
}

fn created(screen: &mut Screen) -> FirstStart {
    match screen.key(ctrl('s')) {
        Step::Create(first) => first,
        other => panic!("expected a create, got {other:?}"),
    }
}

#[test]
fn the_form_has_five_fields_the_secret_ones_masked_and_the_focus_marked_by_a_cursor() {
    let mut screen = first_start();
    let rule = rule();
    let empty = page(
        &[
            HEADER,
            &rule,
            INTRO[0],
            INTRO[1],
            INTRO[2],
            "  Vultr API key             _",
            "  Vultr private network     (its name in your Vultr account)",
            "  Tailscale client id",
            "  Tailscale client secret",
            "  Cloudflare API token      (optional: for public addresses)",
        ],
        BAR,
    );
    assert_eq!(text(&screen), empty);

    type_text(&mut screen, "abc12345");

    let typed = page(
        &[
            HEADER,
            &rule,
            INTRO[0],
            INTRO[1],
            INTRO[2],
            "  Vultr API key             ••••••••_",
            "  Vultr private network     (its name in your Vultr account)",
            "  Tailscale client id",
            "  Tailscale client secret",
            "  Cloudflare API token      (optional: for public addresses)",
        ],
        BAR,
    );
    assert_eq!(text(&screen), typed);
}

#[test]
fn a_secret_typed_into_a_masked_field_is_in_no_frame_and_not_in_the_debug_text() {
    for masked in [0, 3, 4] {
        let mut screen = first_start();
        for _ in 0..masked {
            screen.key(key(KeyCode::Tab));
        }
        type_text(&mut screen, "s3cr3t");

        assert!(!text(&screen).contains("s3cr3t"), "focused {masked}");
        screen.key(key(KeyCode::Tab));
        assert!(!text(&screen).contains("s3cr3t"), "left {masked}");
    }
    let mut screen = filled_with(["s3cr3t", "orchard-net", "tsid", "s3cr3t", "s3cr3t"]);

    assert!(!format!("{:?}", created(&mut screen)).contains("s3cr3t"));
}

#[test]
fn a_key_that_types_no_character_leaves_the_field_as_it_is() {
    let mut screen = first_start();

    screen.key(key(KeyCode::Backspace));
    screen.key(ctrl('a'));
    screen.key(press('\u{7}'));
    screen.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT));

    assert_eq!(rows(&screen, 80, 24)[5], "  Vultr API key             _");
}

#[test]
fn tab_moves_forward_back_tab_backward_both_round_the_ends_and_q_and_c_are_letters() {
    let mut screen = first_start();

    type_text(&mut screen, "qc");
    screen.key(key(KeyCode::Tab));
    type_text(&mut screen, "ab");
    screen.key(key(KeyCode::BackTab));
    screen.key(key(KeyCode::Backspace));
    for _ in 0..4 {
        screen.key(key(KeyCode::Tab));
    }

    let shown = rows(&screen, 80, 24);
    assert_eq!(shown[5], "  Vultr API key             •");
    assert_eq!(shown[6], "  Vultr private network     ab");

    screen.key(key(KeyCode::Tab));
    assert_eq!(rows(&screen, 80, 24)[5], "  Vultr API key             •_");
    screen.key(key(KeyCode::BackTab));
    assert_eq!(rows(&screen, 80, 24)[9], "  Cloudflare API token      _");
}

#[test]
fn ctrl_s_on_an_empty_form_names_every_required_field_but_not_the_optional_one_on_rows_that_fit() {
    let mut screen = first_start();

    assert!(is_stay(screen.key(ctrl('s'))));

    let shown = rows(&screen, 80, 24);
    assert_eq!(
        shown[11],
        "  Still empty: Vultr API key, Vultr private network, Tailscale client id,"
    );
    assert_eq!(shown[12], "  Tailscale client secret");
}

#[test]
fn a_long_value_shows_its_last_49_characters_and_the_cursor() {
    let mut screen = first_start();
    screen.key(key(KeyCode::Tab));

    type_text(
        &mut screen,
        &format!("{}{}", "x".repeat(11), "0123456789".repeat(5)),
    );

    let want = format!(
        "  Vultr private network     123456789{}_",
        "0123456789".repeat(4)
    );
    assert_eq!(rows(&screen, 80, 24)[6], want);
}

#[test]
fn ctrl_s_with_every_required_field_filled_creates_with_what_was_typed_and_no_cloudflare() {
    let first = created(&mut filled());

    assert_eq!(first.vultr_network, "orchard-net");
    assert_eq!(first.tailscale_client_id, "tsid");
    assert_eq!(reveal(&first.vultr_api_key), "vk1");
    assert_eq!(reveal(&first.tailscale_client_secret), "tss");
    assert!(first.cloudflare.is_none());
}

#[test]
fn ctrl_s_with_a_required_field_empty_names_what_is_missing_until_the_next_key() {
    let mut screen = first_start();
    type_text(&mut screen, "abc12345");
    screen.key(key(KeyCode::Tab));
    type_text(&mut screen, "orchard-net");
    screen.key(key(KeyCode::Tab));

    assert!(is_stay(screen.key(ctrl('s'))));

    let rows_now = rows(&screen, 80, 24);
    assert_eq!(rows_now[5], "  Vultr API key             ••••••••");
    assert_eq!(rows_now[6], "  Vultr private network     orchard-net");
    assert_eq!(rows_now[7], "  Tailscale client id       _");
    assert_eq!(
        rows_now[11],
        "  Still empty: Tailscale client id, Tailscale client secret"
    );
    screen.key(press('x'));
    assert_eq!(rows(&screen, 80, 24)[11], "");
}

#[test]
fn ctrl_s_with_any_one_required_field_empty_creates_nothing_and_names_that_field() {
    let values = ["vk1", "orchard-net", "tsid", "tss"];
    for (empty, label) in REQUIRED.iter().enumerate() {
        let mut screen = first_start();
        for (i, value) in values.iter().enumerate() {
            if i != empty {
                type_text(&mut screen, value);
            }
            screen.key(key(KeyCode::Tab));
        }

        assert!(is_stay(screen.key(ctrl('s'))), "{label}");
        assert_eq!(rows(&screen, 80, 24)[11], format!("  Still empty: {label}"));
    }
}

#[test]
fn ctrl_s_with_a_token_typed_creates_with_it() {
    let mut screen = filled_with(["vk1", "orchard-net", "tsid", "tss", "cf_TOKEN-0123.abc"]);

    let first = created(&mut screen);

    assert_eq!(
        reveal(&first.cloudflare.expect("a token was typed")),
        "cf_TOKEN-0123.abc"
    );
}

#[test]
fn a_cloudflare_token_that_cannot_be_one_ends_the_start_on_the_form_and_is_not_drawn() {
    let mut screen = filled_with(["vk1", "orchard-net", "tsid", "tss", "not a token"]);

    assert!(is_stay(screen.key(ctrl('s'))));

    let shown = text(&screen);
    assert!(
        shown.contains("The first start stopped: a token must be one or more of A-Za-z0-9._=+/-")
    );
    assert!(!shown.contains("not a token"));
}

#[test]
fn esc_and_ctrl_c_quit_even_in_the_middle_of_a_field() {
    for quit in [key(KeyCode::Esc), ctrl('c')] {
        let mut screen = first_start();
        type_text(&mut screen, "abc");

        assert!(is_quit(screen.key(quit)));
    }
}
