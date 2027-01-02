//! The first start's checks on the screen: the creating page while they run, the lines when they
//! are ok, and the form with the lines when one failed.

use crossterm::event::KeyCode;
use drydock::screen::{Msg, Screen, Step};
use drydock::vendor::Check;
use drydock_core::error::Error;

use super::*;

const BAR: &str = "Tab next field   Ctrl-s create   Esc quit";
const HEADER: &str = " drydock ─ first start";
const REFUSED: &str = "Vultr refused the call or did not answer: check the API key and that this Mac's address is allowed in Vultr";

// The first-start form with the required fields typed and the focus on the last, then Ctrl-s.
fn checking() -> Screen {
    checking_with("")
}

// The same, with `token` typed in the optional Cloudflare field.
fn checking_with(token: &str) -> Screen {
    let mut screen = unlock();
    missing(&mut screen);
    for value in ["vk1", "ewr", "orchard-net", "tsid", "tss"] {
        type_text(&mut screen, value);
        screen.key(key(KeyCode::Tab));
    }
    type_text(&mut screen, token);
    screen.key(key(KeyCode::BackTab));
    assert!(matches!(screen.key(ctrl('s')), Step::Create(_)));
    screen
}

fn ok(what: &'static str, note: &str) -> Check {
    Check {
        what,
        outcome: Ok(note.to_owned()),
    }
}

fn bad(what: &'static str, why: &str) -> Check {
    Check {
        what,
        outcome: Err(why.to_owned()),
    }
}

fn all_ok() -> Vec<Check> {
    vec![
        ok("Vultr network", "found in region ewr"),
        ok("Vultr OS", "\"Ubuntu 26.04 LTS x64\" is listed"),
        ok("Tailscale", "tailnet example-tailnet.ts.net"),
    ]
}

fn one_failed() -> Vec<Check> {
    vec![
        bad(
            "Vultr network",
            "no network described \"orchard-net\" in your Vultr account",
        ),
        ok("Vultr OS", "\"Ubuntu 26.04 LTS x64\" is listed"),
        bad("Tailscale", REFUSED),
    ]
}

// The form as typed with `below` under the six fields.
fn form_page(below: &[&str]) -> String {
    let rule = rule();
    let mut top = vec![
        HEADER,
        &rule,
        "  Not set up in vault \"ops\". Paste the values below.",
        "",
        "  Vultr API key             •••",
        "  Default region            ewr",
        "  Vultr private network     orchard-net",
        "  Tailscale client id       tsid",
        "  Tailscale client secret   •••_",
        "  Cloudflare API token      (optional: for public addresses)",
    ];
    if !below.is_empty() {
        top.push("");
        top.extend(below);
    }
    page(&top, BAR)
}

#[test]
fn when_every_check_is_ok_the_page_shows_the_lines_and_goes_on_making_the_item() {
    let mut screen = checking();

    screen.on(Msg::Checked(all_ok()));

    let rule = rule();
    let want = page(
        &[
            HEADER,
            &rule,
            "  Checking each credential, read-only:",
            "   Vultr network  ok   found in region ewr",
            "   Vultr OS       ok   \"Ubuntu 26.04 LTS x64\" is listed",
            "   Tailscale      ok   tailnet example-tailnet.ts.net",
            "",
            "  Making the operator item …",
            "",
            "  The settings, the SSH Key item \"admin key\", then the operator item,",
            "  in vault \"ops\".",
            "  1Password may ask once more.",
            "",
            "  The settings are recorded with region ewr and server size vc2-1c-2gb;",
            "  change them in the settings item in 1Password.",
        ],
        "Ctrl-c quit",
    );
    assert_eq!(text(&screen), want);
}

#[test]
fn when_a_check_fails_the_form_comes_back_as_typed_with_the_lines_and_the_long_reason_wrapped() {
    let mut screen = checking();

    screen.on(Msg::Checked(one_failed()));

    assert_eq!(
        text(&screen),
        form_page(&[
            "  Checking each credential, read-only:",
            "   Vultr network  ✗ no network described \"orchard-net\" in your Vultr account",
            "   Vultr OS       ok   \"Ubuntu 26.04 LTS x64\" is listed",
            "   Tailscale      ✗ Vultr refused the call or did not answer: check the API",
            "                    key and that this Mac's address is allowed in Vultr",
            "",
            "  Nothing was written to 1Password. Fix what failed, then press Ctrl-s.",
        ])
    );
}

#[test]
fn the_first_key_after_failed_checks_clears_the_lines_and_keeps_what_was_typed() {
    let mut screen = checking();
    screen.on(Msg::Checked(one_failed()));

    screen.key(press('x'));

    let rows = rows(&screen, 80, 24);
    assert_eq!(rows[8], "  Tailscale client secret   ••••_");
    assert!(rows[11..22].iter().all(|row| row.is_empty()), "{rows:?}");
}

#[test]
fn a_creation_that_fails_after_ok_checks_returns_to_the_form_without_the_lines() {
    let mut screen = checking();
    screen.on(Msg::Checked(all_ok()));

    screen.on(Msg::Created(Err(Error::failure("op item create failed"))));

    assert_eq!(
        text(&screen),
        form_page(&["  The first start stopped: op item create failed"])
    );
}

#[test]
fn a_network_name_wider_than_a_row_is_cut_into_rows_so_none_runs_off_the_page() {
    let name = "orchard-production-private-network-amsterdam-primary-01-and-more";
    let mut screen = checking();

    screen.on(Msg::Checked(vec![bad(
        "Vultr network",
        &format!("no network described \"{name}\" in your Vultr account"),
    )]));

    let shown = rows(&screen, 80, 24);
    assert!(
        shown[2..22].iter().all(|row| row.chars().count() <= 76),
        "{shown:?}"
    );
    assert!(shown.concat().replace(' ', "").contains(name), "{shown:?}");
}

#[test]
fn four_failed_checks_with_the_cloudflare_one_wrapped_fit_the_page_with_the_form() {
    let mut screen = checking();
    let mut lines = one_failed();
    lines.push(bad(
        "Cloudflare",
        "the token sees domains in more than one Cloudflare account: limit the token to one account, in Cloudflare",
    ));

    screen.on(Msg::Checked(lines));

    assert_eq!(
        text(&screen),
        form_page(&[
            "  Checking each credential, read-only:",
            "   Vultr network  ✗ no network described \"orchard-net\" in your Vultr account",
            "   Vultr OS       ok   \"Ubuntu 26.04 LTS x64\" is listed",
            "   Tailscale      ✗ Vultr refused the call or did not answer: check the API",
            "                    key and that this Mac's address is allowed in Vultr",
            "   Cloudflare     ✗ the token sees domains in more than one Cloudflare",
            "                    account: limit the token to one account, in Cloudflare",
            "",
            "  Nothing was written to 1Password. Fix what failed, then press Ctrl-s.",
        ])
    );
}

#[test]
fn when_a_cloudflare_check_is_ok_too_the_page_says_the_cloudflare_item_is_made_before_the_operator_item()
 {
    let mut screen = checking_with("cf_TOKEN-0123.abc");
    let mut lines = all_ok();
    lines.push(ok(
        "Cloudflare",
        "token valid; 1 domain found: example.test",
    ));

    screen.on(Msg::Checked(lines));

    let shown = rows(&screen, 80, 24);
    assert_eq!(
        shown[6],
        "   Cloudflare     ok   token valid; 1 domain found: example.test"
    );
    assert_eq!(
        shown[10],
        "  The settings, \"admin key\", \"cloudflare\", then the operator item,"
    );
}
