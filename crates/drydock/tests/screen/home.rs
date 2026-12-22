use crossterm::event::KeyCode;
use drydock::screen::{AppRow, Home, Screen, ServerRow};
use drydock_core::types::Port;

use super::*;

pub const BAR: &str = "n new server   c Cloudflare   q quit";
pub const BAR_WITH_ROWS: &str =
    "Up/Down select   a add app   t toolchain   D destroy   c Cloudflare   q quit";
pub const HEADER: &str =
    " drydock                                                              vault ops";
pub const HEAD: &str = "  SERVER / APP      ADDRESS                               PORT       STATE";

pub(super) fn app(name: &str, address: &str, port: u32) -> AppRow {
    AppRow {
        name: name.to_owned(),
        address: address.to_owned(),
        port: Port::try_from(port).unwrap(),
        state: "ok".to_owned(),
    }
}

pub(super) fn server(name: &str, state: &str, apps: Vec<AppRow>) -> ServerRow {
    ServerRow {
        name: name.to_owned(),
        address: "sgp 2 GB".to_owned(),
        profiles: "base, private".to_owned(),
        state: state.to_owned(),
        apps,
    }
}

pub(super) fn home(servers: Vec<ServerRow>) -> Screen {
    let mut screen = Screen::new(Home::default());
    screen.on(Msg::Unlocked(Ok(Some(Home {
        vault: VAULT.to_owned(),
        servers,
        ..Home::default()
    }))));
    screen
}

#[test]
fn home_lists_each_server_with_its_profiles_and_its_apps_in_a_tree_and_says_when_there_are_none() {
    let orchard = server(
        "orchard",
        "machine ok",
        vec![
            app("tally", "private  tally.example-tailnet.ts.net", 18080),
            app("lantern", "public   lantern.example.test", 18081),
        ],
    );
    let rule = rule();
    let with_servers = page(
        &[
            HEADER,
            &rule,
            HEAD,
            "> orchard           sgp 2 GB                                         machine ok",
            "                    profiles: base, private",
            "   ├ tally          private  tally.example-tailnet.ts.net 18080      ok",
            "   └ lantern        public   lantern.example.test         18081      ok",
            "  harbor            sgp 2 GB                                         not checked",
            "                    profiles: base, private, development, desk",
        ],
        BAR_WITH_ROWS,
    );
    let none = page(&[HEADER, &rule, HEAD, "  No servers yet."], BAR);
    let mut harbor = server("harbor", "not checked", vec![]);
    harbor.profiles = "base, private, development, desk".to_owned();

    assert_eq!(text(&home(vec![orchard, harbor])), with_servers);
    assert_eq!(text(&home(vec![])), none);
}

#[test]
fn a_note_is_shown_under_the_table_and_wrapped_at_76_characters() {
    let noted = |note: &str| {
        let mut screen = Screen::new(Home::default());
        screen.on(Msg::Unlocked(Ok(Some(Home {
            vault: VAULT.to_owned(),
            servers: vec![],
            note: Some(note.to_owned()),
            defaults: None,
            ..Home::default()
        }))));
        rows(&screen, 80, 24)
    };

    let short = noted("step 3 failed: boom");
    let long = noted(&["word"; 20].join(" "));

    assert_eq!(short[3], "  No servers yet.");
    assert_eq!(short[4], "");
    assert_eq!(short[5], "  step 3 failed: boom");
    assert_eq!(short[6], "");
    assert_eq!(long[5], format!("  {}", ["word"; 15].join(" ")));
    assert_eq!(long[6], format!("  {}", ["word"; 5].join(" ")));
}

#[test]
fn a_cell_wider_than_its_column_is_cut_with_an_ellipsis_and_the_state_is_cut_at_the_edge() {
    let screen = home(vec![server(
        "a-very-long-server-name",
        "abcdefghijklmnop",
        vec![],
    )]);

    assert_eq!(
        rows(&screen, 80, 24)[3],
        format!(
            "> a-very-long-serv… {:<38}{:<11}abcdefghij…",
            "sgp 2 GB", ""
        )
    );
}

#[test]
fn home_names_the_vault_in_its_header_and_q_quits() {
    let mut screen = home(vec![]);

    assert_eq!(rows(&screen, 80, 24)[0], HEADER);
    assert!(is_quit(screen.key(press('q'))));
}

#[test]
fn a_terminal_smaller_than_80_by_24_gets_one_line_saying_so() {
    let screen = unlock();

    let narrow = rows(&screen, 79, 24);
    let low = rows(&screen, 80, 23);

    assert_eq!(narrow[0], "drydock needs a terminal of at least 80 by 24");
    assert_eq!(low[0], "drydock needs a terminal of at least 80 by 24");
    assert!(narrow[1..].iter().chain(&low[1..]).all(String::is_empty));
    assert_eq!(rows(&screen, 20, 24)[0], "drydock needs a term");
}

#[test]
fn a_bigger_terminal_draws_the_same_page_in_its_top_left_corner() {
    let screen = home(vec![server("orchard", "ok", vec![])]);
    let small = rows(&screen, 80, 24);

    let big = rows(&screen, 100, 30);

    assert_eq!(big[..24], small);
    assert!(big[24..].iter().all(String::is_empty));
}

#[test]
fn h_does_nothing_on_home_or_on_the_unlock_page() {
    let mut on_home = home(vec![]);
    let mut on_unlock = unlock();
    let (home_before, unlock_before) = (text(&on_home), text(&on_unlock));

    assert!(is_stay(on_home.key(press('h'))));
    assert!(is_stay(on_unlock.key(press('h'))));

    assert_eq!(text(&on_home), home_before);
    assert_eq!(text(&on_unlock), unlock_before);
}

#[test]
fn ctrl_c_quits_from_every_page_and_esc_only_from_the_first_start_form() {
    let mut first = unlock();
    missing(&mut first);
    let pages = [unlock(), home(vec![]), first];

    for mut screen in pages {
        let before = text(&screen);
        assert!(is_quit(screen.key(ctrl('c'))), "{before}");
    }
    for mut screen in [unlock(), home(vec![])] {
        let before = text(&screen);

        assert!(is_stay(screen.key(key(KeyCode::Esc))));

        assert_eq!(text(&screen), before);
    }
}

#[test]
fn a_home_with_more_rows_than_fit_ends_with_a_line_that_counts_the_rest() {
    // A server row, its profiles line and `apps` app rows: 19 rows fit between the head and the
    // rule.
    let table = [(17, None), (18, Some(2)), (30, Some(14))];
    for (apps, hidden) in table {
        let apps = (1..=apps)
            .map(|n| app(&format!("a{n:02}"), "public   x.example.test", 18080))
            .collect();
        let screen = home(vec![server("orchard", "not checked", apps)]);

        let shown = rows(&screen, 80, 24);

        match hidden {
            None => assert!(shown[21].contains("a17"), "{shown:?}"),
            Some(count) => {
                assert!(shown[20].contains("a16"), "{shown:?}");
                assert_eq!(shown[21], format!("  … {count} more rows"));
            }
        }
        assert_eq!(shown[22], rule());
    }
}
