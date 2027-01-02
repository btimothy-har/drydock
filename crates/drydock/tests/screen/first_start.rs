use crossterm::event::KeyCode;
use drydock::operator::FirstStart;
use drydock::screen::{Msg, Screen, Step, Wanted};
use drydock::vendor::{Check, Listed};
use drydock_core::error::Error;

use super::*;

const BAR: &str = "Tab next field   Ctrl-s create   Esc quit";
const REQUIRED: [&str; 5] = [
    "Vultr API key",
    "Default region",
    "Vultr private network",
    "Tailscale client id",
    "Tailscale client secret",
];
const INTRO: [&str; 2] = ["  Not set up in vault \"ops\". Paste the values below.", ""];
const HEADER: &str = " drydock ─ first start";

fn first_start() -> Screen {
    let mut screen = unlock();
    missing(&mut screen);
    screen
}

// The six fields filled in order.
fn filled_with(values: [&str; 6]) -> Screen {
    let mut screen = first_start();
    for value in values {
        type_text(&mut screen, value);
        screen.key(key(KeyCode::Tab));
    }
    screen
}

// Every required field filled, the optional one left empty.
fn filled() -> Screen {
    filled_with(["vk1", "ewr", "orchard-net", "tsid", "tss", ""])
}

fn created(screen: &mut Screen) -> FirstStart {
    match screen.key(ctrl('s')) {
        Step::Create(first) => first,
        other => panic!("expected a create, got {other:?}"),
    }
}

#[test]
fn the_form_has_six_fields_the_secret_ones_masked_and_the_focus_marked_by_a_cursor() {
    let mut screen = first_start();
    let rule = rule();
    let empty = page(
        &[
            HEADER,
            &rule,
            INTRO[0],
            INTRO[1],
            "  Vultr API key             _",
            "  Default region            (Space lists Vultr's regions)",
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
            "  Vultr API key             ••••••••_",
            "  Default region            (Space lists Vultr's regions)",
            "  Vultr private network     (its name in your Vultr account)",
            "  Tailscale client id",
            "  Tailscale client secret",
            "  Cloudflare API token      (optional: for public addresses)",
        ],
        BAR,
    );
    assert_eq!(text(&screen), typed);
}

// The secret fields, by the label a person reads.
const SECRETS: [&str; 3] = [
    "Vultr API key",
    "Tailscale client secret",
    "Cloudflare API token",
];

fn row_of(screen: &Screen, label: &str) -> String {
    let start = format!("  {label} ");
    rows(screen, 80, 24)
        .into_iter()
        .find(|row| format!("{row} ").starts_with(&start))
        .unwrap_or_else(|| panic!("no row {label}"))
}

#[test]
fn every_secret_is_drawn_as_dots_focused_and_left_and_is_not_in_the_debug_text() {
    for label in SECRETS {
        let mut screen = first_start();
        while !row_of(&screen, label).ends_with('_') {
            screen.key(key(KeyCode::Tab));
        }
        type_text(&mut screen, "s3cr3t");

        assert!(!text(&screen).contains("s3cr3t"), "focused {label}");
        assert!(row_of(&screen, label).ends_with(" ••••••_"), "{label}");
        screen.key(key(KeyCode::Tab));
        assert!(!text(&screen).contains("s3cr3t"), "left {label}");
        assert!(row_of(&screen, label).ends_with(" ••••••"), "{label}");
    }
    let mut screen = filled_with(["s3cr3t", "ewr", "orchard-net", "tsid", "s3cr3t", "s3cr3t"]);

    assert!(!format!("{:?}", created(&mut screen)).contains("s3cr3t"));
}

#[test]
fn a_key_that_types_no_character_leaves_the_field_as_it_is() {
    let mut screen = first_start();

    screen.key(key(KeyCode::Backspace));
    screen.key(ctrl('a'));
    screen.key(press('\u{7}'));
    screen.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT));

    assert_eq!(rows(&screen, 80, 24)[4], "  Vultr API key             _");
}

#[test]
fn tab_moves_forward_back_tab_backward_both_round_the_ends_and_q_and_c_are_letters() {
    let mut screen = first_start();

    type_text(&mut screen, "qc");
    screen.key(key(KeyCode::Tab));
    type_text(&mut screen, "ab");
    screen.key(key(KeyCode::BackTab));
    screen.key(key(KeyCode::Backspace));
    for _ in 0..5 {
        screen.key(key(KeyCode::Tab));
    }

    let shown = rows(&screen, 80, 24);
    assert_eq!(shown[4], "  Vultr API key             •");
    assert_eq!(shown[5], "  Default region            ab");

    screen.key(key(KeyCode::Tab));
    assert_eq!(rows(&screen, 80, 24)[4], "  Vultr API key             •_");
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
        "  Still empty: Vultr API key, Default region, Vultr private network, Tailscale"
    );
    assert_eq!(shown[12], "  client id, Tailscale client secret");
}

#[test]
fn a_long_value_shows_its_last_49_characters_and_the_cursor() {
    let mut screen = first_start();
    screen.key(key(KeyCode::Tab));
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

    assert_eq!(first.region, "ewr");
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
    type_text(&mut screen, "ewr");
    screen.key(key(KeyCode::Tab));
    type_text(&mut screen, "orchard-net");
    screen.key(key(KeyCode::Tab));

    assert!(is_stay(screen.key(ctrl('s'))));

    let rows_now = rows(&screen, 80, 24);
    assert_eq!(rows_now[4], "  Vultr API key             ••••••••");
    assert_eq!(rows_now[5], "  Default region            ewr");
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
    let values = ["vk1", "ewr", "orchard-net", "tsid", "tss"];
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
    let mut screen = filled_with([
        "vk1",
        "ewr",
        "orchard-net",
        "tsid",
        "tss",
        "cf_TOKEN-0123.abc",
    ]);

    let first = created(&mut screen);

    assert_eq!(
        reveal(&first.cloudflare.expect("a token was typed")),
        "cf_TOKEN-0123.abc"
    );
}

#[test]
fn a_cloudflare_token_that_cannot_be_one_ends_the_start_on_the_form_and_is_not_drawn() {
    let mut screen = filled_with(["vk1", "ewr", "orchard-net", "tsid", "tss", "not a token"]);

    assert!(is_stay(screen.key(ctrl('s'))));

    let shown = text(&screen)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(shown.contains(
        "The first start stopped: Cloudflare API token: a token must be one or more of A-Za-z0-9._=+/-"
    ));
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

// The form with the key typed and the focus on the region.
fn at_region(vultr_key: &str) -> Screen {
    let mut screen = first_start();
    type_text(&mut screen, vultr_key);
    screen.key(key(KeyCode::Tab));
    screen
}

// Space: the list asked for, and the key it is read with.
fn asked(screen: &mut Screen) -> (Wanted, String) {
    match screen.key(press(' ')) {
        Step::ListFirst { wanted, key } => (wanted, reveal(&key)),
        other => panic!("expected a list, got {other:?}"),
    }
}

fn regions() -> Vec<Listed> {
    [("ewr", "New Jersey, US"), ("sgp", "Singapore, SG")]
        .map(|(id, note)| Listed {
            id: id.to_owned(),
            note: note.to_owned(),
            group: None,
        })
        .into()
}

#[test]
fn space_reads_the_regions_with_the_key_just_typed_and_a_region_picked_goes_into_the_form() {
    let mut screen = at_region("s3cr3t");

    let (wanted, sent) = asked(&mut screen);
    assert_eq!(sent, "s3cr3t");
    assert!(!text(&screen).contains("s3cr3t"));
    screen.on(Msg::Listed(wanted, Ok(regions())));
    let list = text(&screen);
    assert!(list.starts_with(" drydock ─ first start ─ default region"));
    assert!(!list.contains("s3cr3t"));
    screen.key(key(KeyCode::Down));
    screen.key(key(KeyCode::Enter));

    assert_eq!(
        row_of(&screen, "Default region"),
        "  Default region            sgp_"
    );
    assert_eq!(
        row_of(&screen, "Vultr API key"),
        "  Vultr API key             ••••••"
    );
}

#[test]
fn space_without_a_key_asks_for_the_key_first_and_reads_nothing() {
    let mut screen = at_region("");

    assert!(is_stay(screen.key(press(' '))));

    assert_eq!(
        rows(&screen, 80, 24)[11],
        "  Give the Vultr API key first: the regions are read from Vultr with it"
    );
}

#[test]
fn a_read_that_fails_returns_to_the_form_with_its_error_and_everything_typed() {
    let mut screen = filled_with(["s3cr3t", "ewr", "orchard-net", "tsid", "tss", ""]);
    screen.key(key(KeyCode::Tab));
    let before = rows(&screen, 80, 24);

    let (wanted, _) = asked(&mut screen);
    screen.on(Msg::Listed(
        wanted,
        Err(Error::failure("Vultr refused the key")),
    ));

    let shown = rows(&screen, 80, 24);
    assert_eq!(shown[..11], before[..11]);
    assert_eq!(shown[11], "  Vultr refused the key");
    let first = created(&mut screen);
    assert_eq!(reveal(&first.vultr_api_key), "s3cr3t");
}

#[test]
fn the_answer_to_a_list_that_was_left_does_not_end_the_one_asked_after_it() {
    let mut screen = at_region("wrong");
    let (left, _) = asked(&mut screen);
    screen.key(key(KeyCode::Esc));
    let (wanted, _) = asked(&mut screen);

    screen.on(Msg::Listed(left, Err(Error::failure("late"))));
    assert!(!text(&screen).contains("late"));
    screen.on(Msg::Listed(wanted, Ok(regions())));

    assert!(text(&screen).contains("> ewr"));
}

#[test]
fn a_space_in_another_field_is_typed() {
    let mut screen = first_start();
    screen.key(key(KeyCode::Tab));
    screen.key(key(KeyCode::Tab));

    type_text(&mut screen, "orchard net");

    assert_eq!(
        row_of(&screen, "Vultr private network"),
        "  Vultr private network     orchard net_"
    );
}

#[test]
fn the_form_with_every_check_failed_fits_80_by_24() {
    let mut screen = filled_with([
        "vk1",
        "ewr",
        "a-network-with-a-long-name",
        "tsid",
        "tss",
        "cf",
    ]);
    created(&mut screen);
    let failed = |what, why: &str| Check {
        what,
        outcome: Err(why.to_owned()),
    };

    screen.on(Msg::Checked(vec![
        failed(
            "Vultr network",
            "no network described \"a-network-with-a-long-name\" in region ewr (it is in sgp): make one there at Vultr, with that description and a NAT gateway, or choose sgp",
        ),
        failed("Vultr OS", "Vultr does not list the system \"Ubuntu 26.04 LTS x64\""),
        failed(
            "Tailscale",
            "Tailscale refused the client id and secret or did not answer: check them in the Tailscale console and that this Mac is online",
        ),
        failed("Cloudflare", "Cloudflare refused the token"),
    ]));

    assert!(text(&screen).contains("Nothing was written to 1Password."));
}
