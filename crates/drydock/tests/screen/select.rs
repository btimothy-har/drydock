//! The mark on Home's rows: which row is marked, how a key moves it, what a reader of
//! `Screen::selected` gets, and how it is drawn.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drydock::screen::{AppRow, Home, Msg, Screen, Selected, ServerRow};
use drydock_core::types::Port;
use drydock_core::types::{AppName, ServerName};

use super::home::{BAR, BAR_WITH_ROWS, HEAD};
use super::*;

// A server and the names of its apps, in order.
type Servers<'a> = &'a [(&'a str, &'a [&'a str])];

const HARBOR_AND_ORCHARD: Servers = &[("harbor", &["lantern", "tally"]), ("orchard", &[])];

fn home_of(servers: Servers) -> Home {
    let row = |name: &str, apps: &[&str]| ServerRow {
        name: name.to_owned(),
        address: "sgp 2 GB".to_owned(),
        profiles: "base, private".to_owned(),
        state: "ok".to_owned(),
        apps: apps
            .iter()
            .map(|app| AppRow {
                name: (*app).to_owned(),
                address: "public   x.example.test".to_owned(),
                port: Port::try_from(18080).unwrap(),
                state: "ok".to_owned(),
            })
            .collect(),
    };
    Home {
        vault: VAULT.to_owned(),
        servers: servers.iter().map(|(name, apps)| row(name, apps)).collect(),
        note: None,
        defaults: None,
        ..Home::default()
    }
}

fn screen_of(servers: Servers) -> Screen {
    let mut screen = unlock();
    screen.on(Msg::Unlocked(Ok(Some(home_of(servers)))));
    screen
}

fn server(name: &str) -> Option<Selected> {
    Some(Selected::Server(
        ServerName::try_from(name.to_owned()).unwrap(),
    ))
}

fn app(server: &str, app: &str) -> Option<Selected> {
    Some(Selected::App(
        ServerName::try_from(server.to_owned()).unwrap(),
        AppName::try_from(app.to_owned()).unwrap(),
    ))
}

#[test]
fn the_first_row_is_marked_and_up_down_j_k_move_the_mark_over_servers_and_apps_in_the_order_drawn()
{
    let mut screen = screen_of(HARBOR_AND_ORCHARD);
    let mut marked = vec![screen.selected()];

    for event in [
        key(KeyCode::Down),
        key(KeyCode::Down),
        press('j'),
        press('k'),
        key(KeyCode::Up),
    ] {
        assert!(is_stay(screen.key(event)));
        marked.push(screen.selected());
    }

    assert_eq!(
        marked,
        [
            server("harbor"),
            app("harbor", "lantern"),
            app("harbor", "tally"),
            server("orchard"),
            app("harbor", "tally"),
            app("harbor", "lantern"),
        ]
    );
}

#[test]
fn the_mark_ends_at_the_last_row_and_at_the_first_row() {
    for (event, ends_on) in [
        (key(KeyCode::Down), server("orchard")),
        (press('j'), server("orchard")),
        (key(KeyCode::Up), server("harbor")),
        (press('k'), server("harbor")),
    ] {
        let mut screen = screen_of(HARBOR_AND_ORCHARD);

        for _ in 0..6 {
            screen.key(event);
        }

        assert_eq!(screen.selected(), ends_on, "{event:?}");
    }
}

#[test]
fn nothing_is_selected_with_no_servers_or_off_home() {
    // The unlock page holds the servers its screen was started with.
    let rows = [
        ("empty", screen_of(&[])),
        ("unlock page", Screen::new(home_of(HARBOR_AND_ORCHARD))),
    ];

    for (case, mut screen) in rows {
        let before = text(&screen);

        assert!(is_stay(screen.key(key(KeyCode::Down))), "{case}");

        assert_eq!((screen.selected(), text(&screen)), (None, before), "{case}");
    }
}

// The rows of HARBOR_AND_ORCHARD as drawn when the mark is not on them.
const ROWS: [&str; 6] = [
    "  harbor            sgp 2 GB                                         ok",
    "                    profiles: base, private",
    "   ├ lantern        public   x.example.test               18080      ok",
    "   └ tally          public   x.example.test               18080      ok",
    "  orchard           sgp 2 GB                                         ok",
    "                    profiles: base, private",
];

#[test]
fn the_marked_row_begins_with_an_arrow_in_the_two_columns_every_other_row_leaves_blank() {
    // The rows the mark stops on, one Down after another: a profiles line is never marked.
    for (downs, at) in [0, 2, 3, 4].into_iter().enumerate() {
        let mut screen = screen_of(HARBOR_AND_ORCHARD);
        for _ in 0..downs {
            screen.key(key(KeyCode::Down));
        }
        let expected: Vec<String> = ROWS
            .iter()
            .enumerate()
            .map(|(i, row)| {
                if i == at {
                    format!("> {}", &row[2..])
                } else {
                    (*row).to_owned()
                }
            })
            .collect();

        let shown = rows(&screen, 80, 24);

        assert_eq!(
            (&shown[2], &shown[3..9]),
            (&HEAD.to_owned(), &expected[..]),
            "{downs}"
        );
    }
}

#[test]
fn the_key_bar_names_the_movement_keys_only_where_there_are_rows_to_select() {
    let on_an_app = || {
        let mut screen = screen_of(HARBOR_AND_ORCHARD);
        screen.key(key(KeyCode::Down));
        screen
    };
    let cases = [
        (screen_of(HARBOR_AND_ORCHARD), BAR_WITH_ROWS),
        (
            on_an_app(),
            "Up/Down select   n new server   a add app   x remove   c Cloudflare   q quit",
        ),
        (screen_of(&[]), BAR),
    ];

    for (screen, bar) in cases {
        assert_eq!(rows(&screen, 80, 24)[23], format!("  {bar}"));
    }
}

#[test]
fn a_reload_keeps_the_mark_on_the_same_row_by_name_else_on_the_row_now_at_its_position() {
    const AFTER_ASTER: Servers = &[("aster", &[]), ("harbor", &["lantern", "tally"])];
    // (case, downs before the reload, the rows reloaded, the row marked then, the row after Up,
    // the row the arrow is drawn on)
    type Row<'a> = (
        &'a str,
        usize,
        Servers<'a>,
        Option<Selected>,
        Option<Selected>,
        Option<&'a str>,
    );
    let cases: [Row; 5] = [
        (
            "the row moved down",
            2,
            AFTER_ASTER,
            app("harbor", "tally"),
            app("harbor", "lantern"),
            Some("└ tally"),
        ),
        (
            "the row is gone and another is at its position",
            2,
            &[("harbor", &["lantern"]), ("orchard", &[])],
            server("orchard"),
            app("harbor", "lantern"),
            Some("orchard"),
        ),
        (
            "the row is gone and the list is shorter",
            2,
            &[("harbor", &[])],
            server("harbor"),
            server("harbor"),
            Some("harbor"),
        ),
        ("no rows are left", 2, &[], None, None, None),
        (
            "no key was pressed, so no row is the marked one yet",
            0,
            AFTER_ASTER,
            server("aster"),
            server("aster"),
            Some("aster"),
        ),
    ];

    for (case, downs, reloaded, marked, then_up, arrow) in cases {
        let mut screen = screen_of(HARBOR_AND_ORCHARD);
        for _ in 0..downs {
            screen.key(key(KeyCode::Down));
        }

        screen.on(Msg::Reloaded(home_of(reloaded)));
        let drawn = rows(&screen, 80, 24)[3..21]
            .iter()
            .find(|row| row.starts_with("> "))
            .map(|row| row[2..20].trim().to_owned());
        let selected = screen.selected();
        screen.key(key(KeyCode::Up));

        assert_eq!(
            (selected, screen.selected(), drawn.as_deref()),
            (marked, then_up, arrow),
            "{case}"
        );
    }
}

#[test]
fn a_row_that_comes_back_after_a_reload_without_it_is_marked_again() {
    let mut screen = screen_of(HARBOR_AND_ORCHARD);
    for _ in 0..3 {
        screen.key(key(KeyCode::Down));
    }

    screen.on(Msg::Reloaded(home_of(&[])));
    assert_eq!(screen.selected(), None);
    screen.on(Msg::Reloaded(home_of(HARBOR_AND_ORCHARD)));

    assert_eq!(screen.selected(), server("orchard"));
}

#[test]
fn a_reload_replaces_the_home_shown_and_changes_nothing_on_the_unlock_page() {
    let reloaded = || Home {
        vault: "other".to_owned(),
        ..home_of(HARBOR_AND_ORCHARD)
    };
    let mut screen = screen_of(&[]);

    screen.on(Msg::Reloaded(reloaded()));

    let shown = rows(&screen, 80, 24);
    assert!(shown[0].ends_with("vault other"), "{}", shown[0]);
    assert_eq!(screen.selected(), server("harbor"));
    assert!(text(&screen).contains("lantern"), "{}", text(&screen));
    let mut unlocking = unlock();
    let before = text(&unlocking);
    unlocking.on(Msg::Reloaded(reloaded()));
    assert_eq!(text(&unlocking), before);
}

#[test]
fn the_list_scrolls_so_the_marked_row_is_drawn_and_the_closing_line_counts_the_rest() {
    // Three servers of seven apps each: 27 lines with their profiles lines, 18 of them drawn.
    let apps: &[&str] = &["a1", "a2", "a3", "a4", "a5", "a6", "a7"];
    let servers: Servers = &[("s1", apps), ("s2", apps), ("s3", apps)];
    // (downs, the first line drawn, the last, the position of the arrow among those drawn, where the
    // rows not drawn are)
    let table = [
        (0, "s1", "└ a7", 0, ""),
        (10, "s1", "└ a7", 12, ""),
        (15, "s1", "└ a7", 17, ""),
        (17, "├ a2", "├ a1", 17, " (3 above, 6 below)"),
        (23, "s2", "└ a7", 17, " (9 above, 0 below)"),
    ];

    for (downs, first, last, arrow, whereabouts) in table {
        let mut screen = screen_of(servers);
        for _ in 0..downs {
            screen.key(key(KeyCode::Down));
        }

        let shown = rows(&screen, 80, 24);

        let drawn = &shown[3..21];
        let name = |row: &String| row[2..20].trim().to_owned();
        assert_eq!(
            (
                name(&drawn[0]),
                name(&drawn[17]),
                drawn.iter().position(|row| row.starts_with("> ")),
                shown[21].as_str()
            ),
            (
                first.to_owned(),
                last.to_owned(),
                Some(arrow),
                format!("  … 9 more rows{whereabouts}").as_str()
            ),
            "{downs} downs"
        );
    }
}

#[test]
fn only_up_down_j_and_k_move_the_mark_and_no_other_key_changes_what_home_shows() {
    let others = [
        press('s'),
        press('D'),
        press('h'),
        key(KeyCode::Left),
        key(KeyCode::Enter),
        key(KeyCode::Backspace),
        ctrl('j'),
        ctrl('k'),
        KeyEvent::new(KeyCode::Char('j'), KeyModifiers::ALT),
        KeyEvent::new(KeyCode::Char('k'), KeyModifiers::ALT),
        KeyEvent::new(KeyCode::Up, KeyModifiers::CONTROL),
        KeyEvent::new(KeyCode::Down, KeyModifiers::ALT),
    ];
    let mut screen = screen_of(HARBOR_AND_ORCHARD);
    screen.key(key(KeyCode::Down));
    let before = text(&screen);

    for event in others {
        assert!(is_stay(screen.key(event)), "{event:?}");

        assert_eq!(
            (screen.selected(), text(&screen)),
            (app("harbor", "lantern"), before.clone()),
            "{event:?}"
        );
    }
}

#[test]
fn the_new_server_form_takes_j_and_k_as_text_and_home_comes_back_with_its_mark() {
    let mut screen = screen_of(HARBOR_AND_ORCHARD);
    screen.key(key(KeyCode::Down));

    screen.key(press('n'));
    screen.key(press('j'));
    screen.key(press('k'));
    let form = text(&screen);
    screen.key(key(KeyCode::Esc));

    assert!(form.contains("jk"), "{form}");
    assert_eq!(screen.selected(), app("harbor", "lantern"));
}

#[test]
fn the_movement_keys_do_nothing_on_the_unlock_page() {
    let mut screen = unlock();
    let before = text(&screen);

    for event in [key(KeyCode::Up), key(KeyCode::Down), press('j'), press('k')] {
        assert!(is_stay(screen.key(event)), "{event:?}");
    }

    assert_eq!((screen.selected(), text(&screen)), (None, before));
}
