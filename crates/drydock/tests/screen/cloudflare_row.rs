//! The Cloudflare row of the Cloud tab: what it says of the token and the domains, `r` on it, and
//! what it keeps across a reload.

use crossterm::event::KeyCode;
use drydock::screen::{Cloudflare, Home, Msg, Screen, Selected, Step};

use super::cloudflare::zones;
use super::home::shown;
use super::*;

const REFUSED: &str = "Cloudflare refused the token or did not answer";

// A Home with no server and no volume, so the Cloudflare row is row 8, and the mark on it.
fn on_the_row(item: bool) -> Screen {
    let mut screen = shown(Home {
        cloudflare_item: item,
        ..Home::default()
    });
    screen.key(key(KeyCode::Down));
    screen.key(key(KeyCode::Down));
    screen
}

fn heard(screen: &mut Screen, answer: Cloudflare) {
    screen.on(Msg::CloudflareRead {
        fresh: false,
        answer,
    });
}

fn row(screen: &Screen) -> String {
    rows(screen, 80, 24)[8].clone()
}

#[test]
fn the_row_says_whether_the_vault_holds_the_token_and_what_cloudflare_last_said() {
    let open = "Tab local   Enter open   r read domains again   q quit";
    let set = "Tab local   Enter set token   r read domains again   q quit";
    // (case, whether the vault holds the item, the answer heard, the row's state, the bar)
    let table = [
        ("no item", false, None, "no token", set),
        ("the item", true, None, "token in 1Password", open),
        (
            "domains",
            true,
            Some(Cloudflare::Domains(zones(&["example.test", "other.test"]))),
            "token in 1Password · domains: example.test, other.test",
            open,
        ),
        (
            "domains, the item not in the list read at unlock",
            false,
            Some(Cloudflare::Domains(zones(&["example.test", "other.test"]))),
            "token in 1Password · domains: example.test, other.test",
            open,
        ),
        (
            "no domains",
            true,
            Some(Cloudflare::Refused(REFUSED.to_owned())),
            "token in 1Password · Cloudflare gave no domains",
            open,
        ),
        (
            "an item that cannot be used",
            true,
            Some(Cloudflare::Unreadable("it has no token".to_owned())),
            "token in 1Password · the item cannot be used",
            open,
        ),
        (
            "1Password could not be read, no item listed",
            false,
            Some(Cloudflare::Unreadable("op timed out".to_owned())),
            "no token · 1Password could not be read",
            set,
        ),
        (
            "the item was deleted since",
            true,
            Some(Cloudflare::NotSet),
            "no token",
            set,
        ),
    ];

    for (case, item, answer, state, bar) in table {
        let mut screen = on_the_row(item);
        if let Some(answer) = answer {
            heard(&mut screen, answer);
        }

        let shown = rows(&screen, 80, 24);
        assert_eq!(
            (shown[8].clone(), shown[23].clone()),
            (format!("> CLOUDFLARE        {state}"), format!("  {bar}")),
            "{case}"
        );
    }
}

#[test]
fn an_answer_heard_on_another_page_is_on_the_row_when_home_comes_back() {
    let mut on_the_page = on_the_row(true);
    on_the_page.key(key(KeyCode::Enter));
    let mut on_the_form = shown(Home {
        cloudflare_item: true,
        ..Home::default()
    });
    on_the_form.key(press('n'));
    let pages = [
        ("the Cloudflare page", on_the_page),
        ("the new server form", on_the_form),
    ];

    for (case, mut screen) in pages {
        screen.on(Msg::CloudflareRead {
            fresh: true,
            answer: Cloudflare::Domains(zones(&["example.test"])),
        });
        screen.key(key(KeyCode::Esc));

        assert_eq!(
            &row(&screen)[2..],
            "CLOUDFLARE        token in 1Password · domains: example.test",
            "{case}"
        );
    }
}

#[test]
fn r_reads_the_domains_again_and_the_row_says_so_until_cloudflare_answers() {
    let mut screen = on_the_row(true);
    heard(&mut screen, Cloudflare::Domains(zones(&["example.test"])));

    let step = screen.key(press('r'));
    let reading = row(&screen);
    let again = screen.key(press('r'));
    heard(&mut screen, Cloudflare::Domains(zones(&["other.test"])));

    assert!(matches!(step, Step::ReadCloudflare { fresh: true }));
    assert_eq!(
        reading,
        "> CLOUDFLARE        reading the domains from Cloudflare …"
    );
    // A second `r` while the first read runs asks nothing more.
    assert!(is_stay(again));
    assert_eq!(
        row(&screen),
        "> CLOUDFLARE        token in 1Password · domains: other.test"
    );
    assert_eq!(screen.selected(), Some(Selected::Cloudflare));
}

#[test]
fn the_domains_heard_are_still_shown_after_a_reload() {
    let mut screen = on_the_row(true);
    heard(&mut screen, Cloudflare::Domains(zones(&["example.test"])));

    screen.on(Msg::Reloaded(Home {
        vault: VAULT.to_owned(),
        cloudflare_item: true,
        ..Home::default()
    }));

    assert_eq!(
        row(&screen),
        "> CLOUDFLARE        token in 1Password · domains: example.test"
    );
}

#[test]
fn a_row_wider_than_78_columns_is_cut_with_an_ellipsis() {
    let mut screen = on_the_row(true);

    heard(
        &mut screen,
        Cloudflare::Domains(zones(&[
            "alpha.example.test",
            "beta.example.test",
            "gamma.example.test",
        ])),
    );

    let shown = row(&screen);
    assert_eq!(
        shown,
        "> CLOUDFLARE        token in 1Password · domains: alpha.example.test, beta.ex…"
    );
    assert_eq!(shown.chars().count(), 78);
}
