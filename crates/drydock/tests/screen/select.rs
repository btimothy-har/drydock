//! The mark on the Cloud tab's rows: which row is marked, how a key moves it through the sections,
//! what a reader of `Screen::selected` gets, the bar of each row, and how it is drawn.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drydock::engine::{Action, VolumeAction};
use drydock::screen::{AppRow, Home, Msg, Screen, Selected, ServerRow, Step};
use drydock_core::types::Port;
use drydock_core::types::VolumeKind::Performance;
use drydock_core::types::{AppName, ServerName, VolumeName};

use super::home::{self, BAR, BAR_WITH_ROWS, HEAD, orchard, shown};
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
        ..ServerRow::default()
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

fn volume(name: &str) -> Option<Selected> {
    Some(Selected::Volume(
        VolumeName::try_from(name.to_owned()).unwrap(),
    ))
}

/// `orchard()` with the free volume spare: every server Home lists holds a volume.
fn spare() -> Home {
    let mut home = orchard();
    (home.volumes).push(home::volume("spare", 40, Performance, None));
    home
}

/// `orchard()` with the server harbor, which holds no volume, the free volume spare, and two
/// volumes no server Home lists holds: lost, recorded on an instance only, and old, whose server
/// is gone.
fn harbor() -> Home {
    let mut home = orchard();
    (home.servers).push(home::server("harbor", "machine ok", Vec::new()));
    (home.volumes).extend([
        home::volume("lost", 40, Performance, Some("instance inst-1")),
        home::volume("old", 40, Performance, Some("gone")),
        home::volume("spare", 40, Performance, None),
    ]);
    home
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
fn the_mark_goes_on_through_the_volumes_to_the_cloudflare_row_and_each_row_has_its_bar() {
    let cloudflare_bar = "Tab local   Enter set token   r read domains again   q quit";
    let cloudflare_open_bar = "Tab local   Enter open   r read domains again   q quit";
    let app_bar = "Tab local   n new   a add app   x remove app   q quit";
    let no_volume_bar = "Tab local   n new volume   q quit";
    let volume_bar = "Tab local   n new volume   g grow   q quit";
    let destroy_bar = "Tab local   n new volume   g grow   D destroy   q quit";
    let attach_bar = "Tab local   n new volume   a attach   g grow   D destroy   q quit";
    let cloudflare = Some(Selected::Cloudflare);
    // (case, the Home, the Downs, the row marked, the first 30 columns of its row, the bar)
    let table = [
        (
            "server",
            orchard(),
            0,
            server("orchard"),
            "> orchard           sgp 2 GB  ",
            BAR_WITH_ROWS,
        ),
        (
            "app",
            orchard(),
            1,
            app("orchard", "tally"),
            ">  ├ tally          private  t",
            app_bar,
        ),
        (
            "last app",
            orchard(),
            2,
            app("orchard", "lantern"),
            ">  └ lantern        public   l",
            app_bar,
        ),
        (
            "volume on a server, a server without one",
            harbor(),
            4,
            volume("data1"),
            "> data1             40 GB     ",
            volume_bar,
        ),
        (
            "free volume, a server without one",
            harbor(),
            7,
            volume("spare"),
            "> spare             40 GB     ",
            attach_bar,
        ),
        (
            "volume on an instance only",
            harbor(),
            5,
            volume("lost"),
            "> lost              40 GB     ",
            attach_bar,
        ),
        (
            "volume on a server gone",
            harbor(),
            6,
            volume("old"),
            "> old               40 GB     ",
            attach_bar,
        ),
        (
            "free volume, every server holds one",
            spare(),
            4,
            volume("spare"),
            "> spare             40 GB     ",
            destroy_bar,
        ),
        (
            "cloudflare",
            orchard(),
            4,
            cloudflare.clone(),
            "> CLOUDFLARE        token in 1",
            cloudflare_open_bar,
        ),
        (
            "no server",
            Home::default(),
            0,
            Some(Selected::NoServer),
            "> No servers yet.",
            BAR,
        ),
        (
            "no volume",
            Home::default(),
            1,
            Some(Selected::NoVolume),
            "> No volumes yet.",
            no_volume_bar,
        ),
        (
            "cloudflare, no token",
            Home::default(),
            2,
            cloudflare,
            "> CLOUDFLARE        no token",
            cloudflare_bar,
        ),
    ];

    for (case, home, downs, selected, row, bar) in table {
        let mut screen = shown(home);
        for _ in 0..downs {
            screen.key(key(KeyCode::Down));
        }

        let shown = rows(&screen, 80, 24);

        let arrowed = shown.iter().find(|row| row.starts_with("> ")).unwrap();
        assert_eq!(
            (
                screen.selected(),
                arrowed.chars().take(30).collect::<String>(),
                shown[23].clone()
            ),
            (selected, row.to_owned(), format!("  {bar}")),
            "{case}"
        );
    }
}

// What a key does on a marked row: nothing (the step `Stay` and the page unchanged), quit, or the
// step it gives and how a row of the page it leaves shown begins.
#[derive(Clone, Copy)]
enum Then {
    Nothing,
    Quit,
    Shows(fn(&Step) -> bool, usize, &'static str),
}

#[test]
fn each_key_acts_on_the_rows_whose_bar_names_it_and_does_nothing_on_the_others() {
    use Then::{Nothing, Quit, Shows};
    let stay: fn(&Step) -> bool = |step| matches!(step, Step::Stay);
    let read_stale: fn(&Step) -> bool =
        |step| matches!(step, Step::ReadCloudflare { fresh: false });
    let read_fresh: fn(&Step) -> bool = |step| matches!(step, Step::ReadCloudflare { fresh: true });
    let toolchain: fn(&Step) -> bool = |step| {
        matches!(step, Step::PlanServer(Action::Toolchain { server, profiles: None, packages: None })
            if server.as_str() == "orchard")
    };
    let destroy: fn(&Step) -> bool = |step| {
        matches!(step, Step::PlanServer(Action::Destroy { name, purge: false })
            if name.as_str() == "orchard")
    };
    let remove: fn(&Step) -> bool = |step| {
        matches!(step, Step::PlanServer(Action::RemoveApp { server, app, purge: false })
            if server.as_str() == "orchard" && app.as_str() == "tally")
    };
    let destroy_volume: fn(&Step) -> bool = |step| matches!(step, Step::PlanVolume(VolumeAction::Destroy { name }) if name.as_str() == "spare");
    let new_server = Shows(stay, 0, " drydock ─ new server");
    let add_app = Shows(read_stale, 0, " drydock ─ add app to \"orchard\"");
    let new_volume = Shows(stay, 0, " drydock ─ new volume");
    let attach = Shows(stay, 0, " drydock ─ attach \"spare\"");
    let grow_data1 = Shows(stay, 0, " drydock ─ grow \"data1\"");
    let grow_spare = Shows(stay, 0, " drydock ─ grow \"spare\"");
    let destroy_spare = Shows(
        destroy_volume,
        0,
        " drydock ─ destroy volume \"spare\" ─ plan",
    );
    let read_mac: fn(&Step) -> bool = |step| matches!(step, Step::ReadMac);
    let local = Shows(read_mac, 0, " drydock     Cloud   [Local]");
    // The marked rows, in the order of the columns below: (case, the Home, the Downs to the row).
    let empty: fn() -> Home = Home::default;
    let orchard: fn() -> Home = orchard;
    let marked = [
        ("server", orchard, 0),
        ("app", orchard, 1),
        ("no server", empty, 0),
        ("volume, a server without one", harbor, 4),
        ("free volume", harbor, 7),
        ("free volume, no server without one", spare, 4),
        ("no volume", empty, 1),
        ("cloudflare", orchard, 4),
    ];
    // (key, what it does on: server, app, no server, volume, free volume, free volume with no
    // server to attach it to, no volume, cloudflare)
    let table: [(KeyEvent, [Then; 8]); 12] = [
        (
            press('n'),
            [
                new_server, new_server, new_server, new_volume, new_volume, new_volume, new_volume,
                Nothing,
            ],
        ),
        (
            press('a'),
            [
                add_app, add_app, Nothing, Nothing, attach, Nothing, Nothing, Nothing,
            ],
        ),
        (
            press('u'),
            [
                Shows(toolchain, 0, " drydock ─ toolchain \"orchard\" ─ plan"),
                Nothing,
                Nothing,
                Nothing,
                Nothing,
                Nothing,
                Nothing,
                Nothing,
            ],
        ),
        (
            press('g'),
            [
                Nothing, Nothing, Nothing, grow_data1, grow_spare, grow_spare, Nothing, Nothing,
            ],
        ),
        (
            press('D'),
            [
                Shows(destroy, 0, " drydock ─ destroy \"orchard\" ─ plan"),
                Nothing,
                Nothing,
                Nothing,
                destroy_spare,
                destroy_spare,
                Nothing,
                Nothing,
            ],
        ),
        (
            press('x'),
            [
                Nothing,
                Shows(
                    remove,
                    0,
                    " drydock ─ remove \"tally\" from \"orchard\" ─ plan",
                ),
                Nothing,
                Nothing,
                Nothing,
                Nothing,
                Nothing,
                Nothing,
            ],
        ),
        (
            key(KeyCode::Enter),
            [
                Shows(stay, 0, " drydock ─ server \"orchard\""),
                Nothing,
                Nothing,
                Nothing,
                Nothing,
                Nothing,
                Nothing,
                Shows(read_fresh, 2, "  Reading the item from 1Password"),
            ],
        ),
        (
            press('r'),
            [
                Nothing,
                Nothing,
                Nothing,
                Nothing,
                Nothing,
                Nothing,
                Nothing,
                Shows(
                    read_fresh,
                    11,
                    "> CLOUDFLARE        reading the domains from Cloudflare …",
                ),
            ],
        ),
        (press('c'), [Nothing; 8]),
        (press('q'), [Quit; 8]),
        (ctrl('c'), [Quit; 8]),
        (key(KeyCode::Tab), [local; 8]),
    ];

    for (event, thens) in table {
        for ((case, home, downs), then) in marked.iter().zip(thens) {
            let mut screen = shown(home());
            for _ in 0..*downs {
                screen.key(key(KeyCode::Down));
            }
            let before = text(&screen);

            let step = screen.key(event);

            let shown = rows(&screen, 80, 24);
            match then {
                Nothing => assert!(
                    is_stay(step) && text(&screen) == before,
                    "{event:?} on {case}"
                ),
                Quit => assert!(is_quit(step), "{event:?} on {case}"),
                Shows(gives, row, begins) => {
                    assert!(gives(&step), "{event:?} on {case}");
                    assert!(
                        shown[row].starts_with(begins),
                        "{event:?} on {case}: {}",
                        shown[row]
                    );
                }
            }
        }
    }
}

#[test]
fn the_mark_ends_at_the_cloudflare_row_and_at_the_first_row() {
    for (event, ends_on) in [
        (key(KeyCode::Down), Some(Selected::Cloudflare)),
        (press('j'), Some(Selected::Cloudflare)),
        (key(KeyCode::Up), server("harbor")),
        (press('k'), server("harbor")),
    ] {
        let mut screen = screen_of(HARBOR_AND_ORCHARD);

        for _ in 0..8 {
            screen.key(event);
        }

        assert_eq!(screen.selected(), ends_on, "{event:?}");
    }
}

#[test]
fn nothing_is_selected_off_the_cloud_tabs_home() {
    // The unlock page holds the servers its screen was started with.
    let mut local = screen_of(HARBOR_AND_ORCHARD);
    local.key(key(KeyCode::Tab));
    let rows = [
        ("unlock page", Screen::new(home_of(HARBOR_AND_ORCHARD))),
        ("local tab", local),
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
    "                    base, private",
    "   ├ lantern        public   x.example.test               18080      ok",
    "   └ tally          public   x.example.test               18080      ok",
    "  orchard           sgp 2 GB                                         ok",
    "                    base, private",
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
            3,
            &[("harbor", &[])],
            Some(Selected::Cloudflare),
            Some(Selected::NoVolume),
            Some("CLOUDFLARE"),
        ),
        (
            "no server is left",
            1,
            &[],
            Some(Selected::NoVolume),
            Some(Selected::NoServer),
            Some("No volumes yet."),
        ),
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
            .map(|row| {
                row.chars()
                    .skip(2)
                    .take(18)
                    .collect::<String>()
                    .trim()
                    .to_owned()
            });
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
    assert_eq!(screen.selected(), Some(Selected::Cloudflare));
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
    // Three servers of seven apps each: 27 lines with their profiles lines, 13 of them drawn
    // above the line that counts the rest, at 80 by 24 with no volume.
    let apps: &[&str] = &["a1", "a2", "a3", "a4", "a5", "a6", "a7"];
    let servers: Servers = &[("s1", apps), ("s2", apps), ("s3", apps)];
    // (downs, the first line drawn, the last, the position of the arrow among those drawn, where the
    // rows not drawn are)
    let table = [
        (0, "s1", "├ a2", 0, ""),
        (10, "s1", "├ a2", 12, ""),
        (16, "├ a5", "s3", 12, " (6 above, 8 below)"),
        (23, "├ a4", "└ a7", 12, " (14 above, 0 below)"),
    ];

    for (downs, first, last, arrow, whereabouts) in table {
        let mut screen = screen_of(servers);
        for _ in 0..downs {
            screen.key(key(KeyCode::Down));
        }

        let shown = rows(&screen, 80, 24);

        let drawn = &shown[3..16];
        let name = |row: &String| row[2..20].trim().to_owned();
        assert_eq!(
            (
                name(&drawn[0]),
                name(&drawn[12]),
                drawn.iter().position(|row| row.starts_with("> ")),
                shown[16].as_str()
            ),
            (
                first.to_owned(),
                last.to_owned(),
                Some(arrow),
                format!("  … 14 more rows{whereabouts}").as_str()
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
