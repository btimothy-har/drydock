//! The Cloudflare row of the Cloud tab: what it says of the token and the domains, `r` on it, and
//! what it keeps across a reload.

use crossterm::event::KeyCode;
use drydock::screen::{Cloudflare, Home, Msg, Screen, Selected, Step};

use super::cloudflare::zones;
use super::home::{home, server, shown};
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

#[test]
fn the_section_says_whether_the_vault_holds_the_token_and_under_it_what_cloudflare_last_said() {
    let open = "Tab local   Enter open   r read domains again   q quit";
    let set = "Tab local   Enter set token   r read domains again   q quit";
    let kept = "token in 1Password";
    // (case, whether the vault holds the item, the answer heard, the heading's state, the lines
    // under it, the bar)
    type Case = (
        &'static str,
        bool,
        Option<Cloudflare>,
        &'static str,
        &'static [&'static str],
        &'static str,
    );
    let table: [Case; 9] = [
        ("no item", false, None, "no token", &[], set),
        ("the item", true, None, kept, &[], open),
        (
            "domains",
            true,
            Some(Cloudflare::Domains(zones(&["example.test", "other.test"]))),
            kept,
            &["example.test", "other.test"],
            open,
        ),
        (
            "domains, the item not in the list read at unlock",
            false,
            Some(Cloudflare::Domains(zones(&["example.test"]))),
            kept,
            &["example.test"],
            open,
        ),
        (
            "answered with none",
            true,
            Some(Cloudflare::Domains(zones(&[]))),
            kept,
            &["No domains."],
            open,
        ),
        (
            "no domains",
            true,
            Some(Cloudflare::Refused(REFUSED.to_owned())),
            kept,
            &["Cloudflare gave no domains"],
            open,
        ),
        (
            "an item that cannot be used",
            true,
            Some(Cloudflare::Unreadable("it has no token".to_owned())),
            kept,
            &["the item cannot be used"],
            open,
        ),
        (
            "1Password could not be read, no item listed",
            false,
            Some(Cloudflare::Unreadable("op timed out".to_owned())),
            "no token · 1Password could not be read",
            &[],
            set,
        ),
        (
            "the item was deleted since",
            true,
            Some(Cloudflare::NotSet),
            "no token",
            &[],
            set,
        ),
    ];

    for (case, item, answer, state, below, bar) in table {
        let mut screen = on_the_row(item);
        if let Some(answer) = answer {
            heard(&mut screen, answer);
        }

        let shown = rows(&screen, 80, 24);
        let mut section = vec![format!("> CLOUDFLARE        {state}")];
        section.extend(below.iter().map(|line| format!("  {line}")));
        section.push(String::new());
        assert_eq!(shown[8..8 + section.len()], section[..], "{case}");
        assert_eq!(shown[23], format!("  {bar}"), "{case}");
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

        let shown = rows(&screen, 80, 24);
        assert_eq!(
            (&shown[8][2..], shown[9].as_str()),
            ("CLOUDFLARE        token in 1Password", "  example.test"),
            "{case}"
        );
    }
}

#[test]
fn r_reads_the_domains_again_and_the_row_says_so_until_cloudflare_answers() {
    let mut screen = on_the_row(true);
    heard(&mut screen, Cloudflare::Domains(zones(&["example.test"])));

    let step = screen.key(press('r'));
    let reading = rows(&screen, 80, 24)[8..10].to_vec();
    let again = screen.key(press('r'));
    heard(&mut screen, Cloudflare::Domains(zones(&["other.test"])));

    assert!(matches!(step, Step::ReadCloudflare { fresh: true }));
    assert_eq!(
        reading,
        [
            "> CLOUDFLARE        token in 1Password",
            "  reading the domains from Cloudflare …"
        ]
    );
    // A second `r` while the first read runs asks nothing more.
    assert!(is_stay(again));
    assert_eq!(
        rows(&screen, 80, 24)[8..10],
        ["> CLOUDFLARE        token in 1Password", "  other.test"]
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
        rows(&screen, 80, 24)[8..10],
        ["> CLOUDFLARE        token in 1Password", "  example.test"]
    );
}

#[test]
fn a_domain_wider_than_78_columns_is_cut_with_an_ellipsis() {
    let mut screen = on_the_row(true);
    let long = format!("{}.example.test", "a".repeat(70));

    heard(&mut screen, Cloudflare::Domains(zones(&[long.as_str()])));

    let shown = rows(&screen, 80, 24)[9].clone();
    assert_eq!(shown, format!("  {}…", &long[..75]));
    assert_eq!(shown.chars().count(), 78);
}

#[test]
fn a_long_list_of_domains_is_cut_like_the_tables() {
    let names: Vec<String> = (0..20).map(|i| format!("d{i:02}.example.test")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut screen = on_the_row(true);

    heard(&mut screen, Cloudflare::Domains(zones(&names)));

    let shown = rows(&screen, 80, 24);
    assert_eq!(shown[8], "> CLOUDFLARE        token in 1Password");
    assert_eq!(shown[9], "  d00.example.test");
    assert_eq!(shown[20], "  d11.example.test");
    assert_eq!(shown[21], "  … 8 more rows");
    assert!(shown[22].starts_with('─'));
}

#[test]
fn domains_leave_a_long_server_table_its_rows_and_keep_three_of_their_own() {
    let servers = (0..8)
        .map(|i| server(&format!("s{i}"), "ok", Vec::new()))
        .collect();
    let mut screen = home(servers);
    heard(
        &mut screen,
        Cloudflare::Domains(zones(&["a.test", "b.test", "c.test"])),
    );

    let shown = rows(&screen, 80, 24);

    let at = shown
        .iter()
        .position(|row| row.starts_with("  CLOUDFLARE"))
        .unwrap();
    assert_eq!(shown[at + 1..at + 3], ["  a.test", "  … 2 more rows"]);
    assert!(
        shown[3..at]
            .iter()
            .filter(|row| row.starts_with("  s"))
            .count()
            >= 5
    );
}

#[test]
fn r_without_a_token_says_the_domains_are_being_read() {
    let mut screen = on_the_row(false);

    screen.key(press('r'));

    assert_eq!(
        rows(&screen, 80, 24)[8..10],
        [
            "> CLOUDFLARE        no token",
            "  reading the domains from Cloudflare …"
        ]
    );
}

#[test]
fn the_mark_has_one_stop_on_the_section_whatever_its_domains() {
    let mut screen = on_the_row(true);
    heard(
        &mut screen,
        Cloudflare::Domains(zones(&["a.test", "b.test"])),
    );

    screen.key(key(KeyCode::Down));
    assert_eq!(screen.selected(), Some(Selected::Cloudflare));

    screen.key(key(KeyCode::Up));
    assert_eq!(screen.selected(), Some(Selected::NoVolume));
}
