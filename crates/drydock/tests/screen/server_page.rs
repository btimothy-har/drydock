//! The server page: Enter on a server's row of Cloud opens it, with what the list has no room
//! for and its toolchain read from the server.

use crossterm::event::{KeyCode, KeyEvent};
use drydock::engine::event::{Ending, Event};
use drydock::engine::{Action, Installed};
use drydock::model::ServerLists;
use drydock::remote::HeldLists;
use drydock::screen::{Home, Msg, Screen, Selected, ServerLogin, Step, Toolchain};
use drydock_core::error::Error;
use drydock_core::types::VolumeKind::Performance;
use drydock_core::types::{DeployKey, Hostname, Profile, ServerName};

use super::home::{HEADER, app, server, shown, volume};
use super::new_server::orchard_plan;
use super::*;

const PAGE_BAR: &str =
    "Esc back   a add app   u update toolchain   p profiles   D destroy   q quit";
// Without the server's lists `u` and `p` do nothing, and the bar does not name them.
const UNREAD_BAR: &str = "Esc back   a add app   D destroy   q quit";
const KEY: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIexampleexampleexampleexampleexampleexamplee";
const SCROLL_KEYS: &str = "Up/Down or j/k, PgUp/PgDn scroll";
// 29 Nov 2026.
const PINNED: u64 = 1795932000;

/// The page of orchard right after it opened, before the read answered.
const READING: [&str; 14] = [
    " drydock ─ cloud server                                                 orchard",
    "────────────────────────────────────────────────────────────────────────────────",
    "  MACHINE           sgp · vc2-1c-2gb",
    "  login             ssh admin@orchard",
    "  volume            data1 · 40 GB · performance",
    "",
    "  TOOLCHAIN         reading …",
    "  profiles          reading …",
    "  extra packages    reading …",
    "  versions          reading …",
    "",
    "  APPS              ADDRESS                               PORT",
    "  tally             private  tally.example-tailnet.ts.net 18080",
    "  lantern           public   lantern.example.test         18081",
];

fn reading_page() -> String {
    page(&READING, UNREAD_BAR)
}

fn name(name: &str) -> ServerName {
    ServerName::try_from(name.to_owned()).unwrap()
}

/// orchard with its apps tally and lantern and the volume data1, in a known tailnet.
fn orchard() -> Home {
    let mut orchard = server(
        "orchard",
        vec![
            app("tally", "private  tally.example-tailnet.ts.net", 18080),
            app("lantern", "public   lantern.example.test", 18081),
        ],
    );
    orchard.host_key = Some(DeployKey::try_from(KEY.to_owned()).unwrap());
    Home {
        servers: vec![orchard],
        volumes: vec![volume("data1", 40, Performance, Some("orchard"))],
        cloudflare_item: true,
        tailnet: Some(Hostname::try_from("example-tailnet.ts.net".to_owned()).unwrap()),
        ..Home::default()
    }
}

// The login of the `read`th read asked.
fn login(read: u64) -> ServerLogin {
    ServerLogin {
        read,
        server: name("orchard"),
        host: "orchard.example-tailnet.ts.net".to_owned(),
        host_key: Some(DeployKey::try_from(KEY.to_owned()).unwrap()),
    }
}

fn reads_orchard(step: &Step, read: u64) -> bool {
    matches!(step, Step::ReadServer(asked) if *asked == login(read))
}

/// `home` with orchard's page open, its read not answered.
fn opened(home: Home) -> Screen {
    let mut screen = shown(home);
    screen.key(key(KeyCode::Enter));
    screen
}

// The lists file of a server that was given `runtime`.
fn runtime() -> HeldLists {
    HeldLists::Recorded(ServerLists {
        profiles: vec![Profile::Runtime],
        packages: vec![],
    })
}

// The answer of the `read`th read asked.
fn answer(read: u64, installed: Option<Installed>, lists: HeldLists) -> Msg {
    Msg::ServerRead(read, Ok(Toolchain { installed, lists }))
}

// The answer of the first read asked, of a server with a toolchain given `runtime`.
fn installed(at: Option<&str>, nixpkgs_date: Option<u64>) -> Msg {
    let switched = Installed {
        at: at.map(str::to_owned),
        nixpkgs_date,
    };
    answer(1, Some(switched), runtime())
}

// orchard's page after its first read answered.
fn read_opened() -> Screen {
    let mut screen = opened(orchard());
    screen.on(installed(Some("23 Dec 15:27"), Some(PINNED)));
    screen
}

enum Act {
    Hear(Box<Msg>),
    Press(KeyEvent),
}

fn hear(msg: Msg) -> Act {
    Act::Hear(Box::new(msg))
}

// (case, the key on the page, its step, row 0 then, what is heard and pressed to come back)
type Away = (
    &'static str,
    char,
    fn(&Step) -> bool,
    &'static str,
    Vec<Act>,
);

/// Each act in turn, and the step of the last key.
fn acts(screen: &mut Screen, acts: Vec<Act>) -> Step {
    let mut step = Step::Stay;
    for act in acts {
        match act {
            Act::Hear(msg) => screen.on(*msg),
            Act::Press(event) => step = screen.key(event),
        }
    }
    step
}

fn destroy(step: &Step) -> bool {
    matches!(step, Step::PlanServer(Action::Destroy { name, purge: false })
        if name.as_str() == "orchard")
}

fn toolchain(step: &Step) -> bool {
    matches!(step, Step::PlanServer(Action::Toolchain { server, profiles: None, packages: None })
        if server.as_str() == "orchard")
}

fn done() -> Msg {
    Msg::Progress(Event::Finished {
        ending: Ending::Done,
    })
}

#[test]
fn enter_on_a_marked_server_opens_its_page_reading_and_asks_for_a_read_of_it() {
    let mut screen = shown(orchard());

    let step = screen.key(key(KeyCode::Enter));

    assert!(reads_orchard(&step, 1), "{step:?}");
    assert_eq!(text(&screen), reading_page());
    assert_eq!(screen.selected(), None);
}

#[test]
fn the_toolchain_block_says_what_the_read_found() {
    let profiles = "  profiles          base, private, runtime";
    let packages = "  extra packages    none";
    let apps = "  APPS              ADDRESS                               PORT";
    // (case, what the read answered, rows 6 to 10)
    let table = [
        (
            "installed",
            installed(Some("23 Dec 15:27"), Some(PINNED)),
            [
                "  TOOLCHAIN         installed 23 Dec 15:27",
                profiles,
                packages,
                "  versions          29 Nov",
                "",
            ],
        ),
        (
            "time unknown",
            installed(None, Some(PINNED)),
            [
                "  TOOLCHAIN         installed",
                profiles,
                packages,
                "  versions          29 Nov",
                "",
            ],
        ),
        (
            "no versions",
            installed(Some("23 Dec 15:27"), None),
            [
                "  TOOLCHAIN         installed 23 Dec 15:27",
                profiles,
                packages,
                "  versions          unknown",
                "",
            ],
        ),
        (
            "installed with packages",
            answer(
                1,
                Some(Installed {
                    at: None,
                    nixpkgs_date: Some(PINNED),
                }),
                HeldLists::Installed(ServerLists {
                    profiles: vec![Profile::Desk],
                    packages: vec!["git".to_owned().try_into().unwrap()],
                }),
            ),
            [
                "  TOOLCHAIN         installed",
                "  profiles          base, private, desk",
                "  extra packages    git",
                "  versions          29 Nov",
                "",
            ],
        ),
        (
            "not installed",
            answer(1, None, HeldLists::Absent),
            [
                "  TOOLCHAIN         not installed",
                "  profiles          no toolchain",
                "  extra packages    no toolchain",
                "",
                apps,
            ],
        ),
        (
            "a lists file that is not valid",
            answer(
                1,
                None,
                HeldLists::Invalid("orchard:toolchain.json: unknown field `x`".to_owned()),
            ),
            [
                "  TOOLCHAIN         not installed",
                "  profiles          not valid: orchard:toolchain.json: unknown field `x`",
                "  extra packages    not valid",
                "",
                apps,
            ],
        ),
        (
            "unreachable",
            Msg::ServerRead(1, Err(Error::failure("server unreachable"))),
            [
                "  TOOLCHAIN         could not be reached",
                "  profiles          could not be reached",
                "  extra packages    could not be reached",
                "  versions          could not be reached",
                "",
            ],
        ),
    ];

    for (case, read, wanted) in table {
        let mut screen = opened(orchard());

        screen.on(read);

        assert_eq!(rows(&screen, 80, 24)[6..11], wanted, "{case}");
    }
}

#[test]
fn the_page_says_a_missing_volume_and_no_apps() {
    let mut free = orchard();
    free.volumes[0].server = None;
    let mut no_apps = orchard();
    no_apps.servers[0].apps.clear();
    // (case, the Home, the row that differs from the reading page, what it says, the rows above
    // the blank ones)
    let table = [
        ("no volume", free, 4, "  volume            none", 14),
        ("no apps", no_apps, 12, "  No apps yet.", 13),
    ];

    for (case, home, row, says, drawn) in table {
        let mut wanted = READING[..drawn].to_vec();
        wanted[row] = says;

        assert_eq!(text(&opened(home)), page(&wanted, UNREAD_BAR), "{case}");
    }
}

#[test]
fn a_long_app_list_scrolls_and_says_how_many_rows_are_out_of_sight() {
    let mut home = orchard();
    home.servers[0].apps = (1..=12)
        .map(|n| app(&format!("a{n:02}"), "public   x.example.test", 18080))
        .collect();
    let mut screen = opened(home);
    let first = rows(&screen, 80, 24);
    assert_eq!(first[2..12], READING[2..12]);
    assert_eq!(
        first[12..21].first().map(String::as_str),
        Some("  a01               public   x.example.test               18080")
    );
    assert_eq!(first[21], format!("  3 more below   {SCROLL_KEYS}"));
    // (key, row 2, row 21)
    let table = [
        (
            press('j'),
            "  login             ssh admin@orchard",
            format!("  1 more above, 2 more below   {SCROLL_KEYS}"),
        ),
        (
            press('k'),
            "  MACHINE           sgp · vc2-1c-2gb",
            format!("  3 more below   {SCROLL_KEYS}"),
        ),
        (
            key(KeyCode::PageDown),
            "",
            format!("  3 more above   {SCROLL_KEYS}"),
        ),
    ];

    for (event, row_2, row_21) in table {
        let step = screen.key(event);

        let shown = rows(&screen, 80, 24);
        assert!(is_stay(step), "{event:?}");
        assert_eq!(
            (shown[2].as_str(), &shown[21]),
            (row_2, &row_21),
            "{event:?}"
        );
    }
    assert_eq!(
        rows(&screen, 80, 24)[20],
        "  a12               public   x.example.test               18080"
    );

    // A read that leaves no versions row leaves one row fewer: the page still shows its end.
    screen.on(answer(1, None, HeldLists::Absent));

    let shown = rows(&screen, 80, 24);
    assert_eq!(shown[21], format!("  2 more above   {SCROLL_KEYS}"));
    assert_eq!(
        shown[20],
        "  a12               public   x.example.test               18080"
    );
}

#[test]
fn only_the_answer_to_the_last_read_asked_fills_the_page() {
    let mut screen = opened(orchard());
    screen.key(key(KeyCode::Esc));
    screen.key(key(KeyCode::Enter));

    screen.on(answer(1, None, HeldLists::Absent));

    assert_eq!(text(&screen), reading_page());
    screen.on(answer(2, None, HeldLists::Absent));
    assert_eq!(
        rows(&screen, 80, 24)[6],
        "  TOOLCHAIN         not installed"
    );
}

#[test]
fn esc_goes_back_to_cloud_with_the_mark_on_the_server() {
    let cloud = text(&shown(orchard()));
    let mut screen = opened(orchard());

    let step = screen.key(key(KeyCode::Esc));

    assert!(is_stay(step));
    assert_eq!(text(&screen), cloud);
    assert_eq!(screen.selected(), Some(Selected::Server(name("orchard"))));
}

#[test]
fn with_no_tailnet_the_page_says_it_could_not_be_reached_and_asks_nothing() {
    let mut screen = shown(Home {
        tailnet: None,
        ..orchard()
    });

    let step = screen.key(key(KeyCode::Enter));

    let shown = rows(&screen, 80, 24);
    assert!(is_stay(step));
    assert_eq!(shown[6], "  TOOLCHAIN         could not be reached");
    assert_eq!(shown[9], "  versions          could not be reached");
}

#[test]
fn keys_the_bar_does_not_name_do_nothing_and_q_quits() {
    let mut screen = opened(orchard());

    for event in [key(KeyCode::Tab), press('n'), press('x'), press('h')] {
        let step = screen.key(event);

        assert!(is_stay(step), "{event:?}");
        assert_eq!(text(&screen), reading_page(), "{event:?}");
    }
    assert!(is_quit(screen.key(press('q'))));
}

#[test]
fn coming_back_from_a_form_a_plan_or_a_run_reads_the_server_again() {
    use Act::Press;
    let add: fn(&Step) -> bool = |step| matches!(step, Step::ReadCloudflare { fresh: false });
    let esc = Press(key(KeyCode::Esc));
    let planned = || hear(Msg::ServerPlanned(Ok(orchard_plan())));
    let table: [Away; 4] = [
        ("add form", 'a', add, " drydock ─ add app", vec![esc]),
        (
            "toolchain plan",
            'u',
            toolchain,
            " drydock ─ update toolchain ─ plan",
            vec![planned(), Press(key(KeyCode::Esc))],
        ),
        (
            "toolchain run",
            'u',
            toolchain,
            " drydock ─ update toolchain ─ plan",
            vec![
                planned(),
                Press(press('y')),
                hear(done()),
                hear(Msg::Ran(Ok(orchard()))),
                Press(press('q')),
            ],
        ),
        (
            "destroy plan",
            'D',
            destroy,
            " drydock ─ destroy server ─ plan",
            vec![planned(), Press(key(KeyCode::Esc))],
        ),
    ];

    for (case, letter, wanted, header, back) in table {
        let mut screen = opened(orchard());
        screen.on(installed(Some("23 Dec 15:27"), Some(PINNED)));

        let step = screen.key(press(letter));

        assert!(wanted(&step), "{case}: {step:?}");
        assert!(rows(&screen, 80, 24)[0].starts_with(header), "{case}");
        let step = acts(&mut screen, back);
        assert!(reads_orchard(&step, 2), "{case}: {step:?}");
        assert_eq!(text(&screen), reading_page(), "{case}");
    }
}

#[test]
fn a_refused_plan_comes_back_to_the_page_with_its_note_and_no_new_read() {
    let mut screen = opened(orchard());
    screen.on(installed(Some("23 Dec 15:27"), Some(PINNED)));
    let read = rows(&screen, 80, 24);
    screen.key(press('u'));

    screen.on(Msg::ServerPlanned(Err(Error::failure("boom"))));

    let shown = rows(&screen, 80, 24);
    assert_eq!(shown[..14], read[..14]);
    assert_eq!(shown[14..16], ["", "  The plan could not be made: boom"]);
}

#[test]
fn the_pages_keys_act_on_its_server_after_a_reload_puts_another_before_it() {
    let mut screen = read_opened();
    let mut reloaded = orchard();
    let birch = server("birch", vec![]);
    reloaded.servers.insert(0, birch);
    screen.on(Msg::Reloaded(reloaded));

    let step = screen.key(press('u'));

    assert!(toolchain(&step), "{step:?}");
}

#[test]
fn t_does_nothing_on_the_page() {
    let mut screen = opened(orchard());
    let before = text(&screen);

    assert!(is_stay(screen.key(press('t'))));

    assert_eq!(text(&screen), before);
}

// The profile list of orchard, the cursor on `at`, with these marks in the order of `Profile::ALL`.
fn profile_list(at: usize, on: [bool; 7]) -> String {
    let names = [
        "base          always on",
        "identity",
        "development",
        "desk",
        "private       always on",
        "runtime",
        "agents",
    ];
    let list: Vec<String> = (names.iter().zip(on).enumerate())
        .map(|(i, (name, on))| {
            let lead = if i == at { ">" } else { " " };
            let mark = if on { "x" } else { " " };
            format!("{lead} [{mark}] {name}")
        })
        .collect();
    let rule = rule();
    let header = header(" drydock ─ profiles", "orchard");
    let mut top = vec![
        &header,
        &rule,
        "  Space turns a profile on or off; Enter plans the toolchain with them.",
        "",
    ];
    top.extend(list.iter().map(String::as_str));
    page(&top, "Up/Down move   Space on/off   Enter plan   Esc back")
}

const RECORDED: [bool; 7] = [true, false, false, false, true, true, false];

#[test]
fn p_lists_the_profiles_the_server_holds_and_base_and_private_do_not_switch() {
    let mut screen = read_opened();

    assert!(is_stay(screen.key(press('p'))));

    assert_eq!(text(&screen), profile_list(0, RECORDED));
    screen.key(press(' '));
    for _ in 0..4 {
        screen.key(key(KeyCode::Down));
    }
    screen.key(press(' '));
    assert_eq!(text(&screen), profile_list(4, RECORDED));
}

#[test]
fn enter_on_the_list_asks_the_plan_of_the_toolchain_with_exactly_the_marked_profiles() {
    let mut screen = read_opened();
    screen.key(press('p'));
    for _ in 0..5 {
        screen.key(key(KeyCode::Down));
    }
    screen.key(press(' '));
    screen.key(key(KeyCode::Down));
    screen.key(press(' '));

    let step = screen.key(key(KeyCode::Enter));

    let Step::PlanServer(asked) = step else {
        panic!("{step:?}")
    };
    assert_eq!(
        asked,
        Action::Toolchain {
            server: name("orchard"),
            profiles: Some(profiles(&["agents"])),
            packages: None,
        }
    );
    assert_eq!(
        rows(&screen, 80, 24)[0],
        header(" drydock ─ update toolchain ─ plan", "orchard")
    );
}

#[test]
fn esc_on_the_list_goes_back_to_the_page_and_reads_the_server_again() {
    let mut screen = read_opened();
    screen.key(press('p'));

    let step = screen.key(key(KeyCode::Esc));

    assert!(reads_orchard(&step, 2), "{step:?}");
    assert_eq!(text(&screen), reading_page());
}

#[test]
fn a_refused_toolchain_plan_from_the_list_comes_back_to_the_page_with_why() {
    let mut screen = opened(orchard());
    screen.on(installed(Some("23 Dec 15:27"), Some(PINNED)));
    let read = rows(&screen, 80, 24);
    screen.key(press('p'));
    screen.key(key(KeyCode::Enter));

    screen.on(Msg::ServerPlanned(Err(Error::failure("boom"))));

    let shown = rows(&screen, 80, 24);
    assert_eq!(shown[..14], read[..14]);
    assert_eq!(shown[14..16], ["", "  The plan could not be made: boom"]);
}

#[test]
fn esc_on_the_plan_of_the_list_goes_back_to_the_page_and_reads_the_server_again() {
    let mut screen = read_opened();
    screen.key(press('p'));
    screen.key(key(KeyCode::Enter));
    screen.on(Msg::ServerPlanned(Ok(orchard_plan())));

    let step = screen.key(key(KeyCode::Esc));

    assert!(reads_orchard(&step, 2), "{step:?}");
    assert_eq!(text(&screen), reading_page());
}

#[test]
fn p_does_nothing_on_the_server_row_of_cloud() {
    let mut screen = shown(orchard());
    let before = text(&screen);

    assert!(is_stay(screen.key(press('p'))));

    assert_eq!(text(&screen), before);
}

#[test]
fn once_the_server_is_gone_the_screen_shows_cloud() {
    use Act::Press;
    let gone = || {
        let mut home = orchard();
        home.servers.clear();
        home.volumes[0].server = None;
        Home {
            vault: VAULT.to_owned(),
            ..home
        }
    };
    let mut confirm: Vec<Act> = "orchard".chars().map(|c| Press(press(c))).collect();
    confirm.push(Press(key(KeyCode::Enter)));
    let mut destroyed = vec![
        Press(press('D')),
        hear(Msg::ServerPlanned(Ok(orchard_plan()))),
    ];
    destroyed.extend(confirm);
    destroyed.extend([hear(done()), hear(Msg::Ran(Ok(gone()))), Press(press('q'))]);
    // (case, what is pressed and heard on the page)
    let table = [
        ("destroyed", destroyed),
        ("reloaded", vec![hear(Msg::Reloaded(gone()))]),
    ];

    for (case, then) in table {
        let mut screen = opened(orchard());

        let step = acts(&mut screen, then);

        let shown = rows(&screen, 80, 24);
        assert!(is_stay(step), "{case}");
        assert_eq!(shown[0], HEADER, "{case}");
        assert_eq!(shown[3], "> No servers yet.", "{case}");
    }
}

#[test]
fn p_and_u_do_nothing_and_the_bar_names_them_only_once_the_read_found_lists_it_can_use() {
    let reading = None;
    let unreachable = Some(Msg::ServerRead(1, Err(Error::failure("unreachable"))));
    let invalid = Some(answer(1, None, HeldLists::Invalid("boom".to_owned())));
    // (case, what the page heard, the bar then)
    let table = [
        ("reading", reading, UNREAD_BAR),
        ("unreachable", unreachable, UNREAD_BAR),
        ("a lists file that is not valid", invalid, UNREAD_BAR),
        (
            "lists",
            Some(installed(Some("23 Dec 15:27"), Some(PINNED))),
            PAGE_BAR,
        ),
    ];

    for (case, heard, bar) in table {
        let mut screen = opened(orchard());
        if let Some(msg) = heard {
            screen.on(msg);
        }

        let shown = rows(&screen, 80, 24);
        assert_eq!(shown[23].trim(), bar, "{case}");
        if bar == UNREAD_BAR {
            for letter in ['p', 'u'] {
                assert!(is_stay(screen.key(press(letter))), "{case}: {letter}");
                assert_eq!(rows(&screen, 80, 24), shown, "{case}: {letter}");
            }
        }
    }
}
