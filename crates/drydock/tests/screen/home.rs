use crossterm::event::KeyCode;
use drydock::screen::{AppRow, Home, Screen, ServerRow, VolumeRow};
use drydock_core::types::Port;
use drydock_core::types::VolumeKind::{self, Performance, Standard};

use super::*;

/// The bar with the mark on the empty servers section.
pub const BAR: &str = "Tab local   n new   q quit";
/// The bar with the mark on a server.
pub const BAR_WITH_ROWS: &str =
    "Tab local   Enter open   n new   a add app   u update   D destroy   q quit";
pub const HEADER: &str =
    " drydock    [Cloud]   Local                                           vault ops";
pub const HEAD: &str = "  SERVERS           ADDRESS                               PORT       STATE";
pub const VOLUMES_HEAD: &str = "  VOLUMES           SIZE      KIND          ATTACHED TO";
/// The rows under the servers of a Home with no volume and no Cloudflare item.
pub const TAIL: [&str; 5] = [
    "",
    VOLUMES_HEAD,
    "  No volumes yet.",
    "",
    "  CLOUDFLARE        no token",
];

pub(super) fn app(name: &str, address: &str, port: u32) -> AppRow {
    AppRow {
        name: name.to_owned(),
        address: address.to_owned(),
        port: Port::try_from(port).unwrap(),
        private: None,
        public: None,
        environment: None,
        services: Vec::new(),
        token_for: None,
        old_key: false,
    }
}

pub(super) fn server(name: &str, apps: Vec<AppRow>) -> ServerRow {
    ServerRow {
        name: name.to_owned(),
        address: "sgp 2 GB".to_owned(),
        apps,
        region: "sgp".to_owned(),
        size: "vc2-1c-2gb".to_owned(),
        ..ServerRow::default()
    }
}

pub(super) fn volume(
    name: &str,
    size_gb: u32,
    kind: VolumeKind,
    server: Option<&str>,
) -> VolumeRow {
    VolumeRow {
        name: name.to_owned(),
        region: "sgp".to_owned(),
        size_gb,
        kind,
        server: server.map(str::to_owned),
        was_on: None,
    }
}

pub(super) fn home(servers: Vec<ServerRow>) -> Screen {
    shown(Home {
        servers,
        ..Home::default()
    })
}

/// The screen once the unlock read `home` in vault ops.
pub(super) fn shown(home: Home) -> Screen {
    let mut screen = Screen::new(Home::default());
    screen.on(Msg::Unlocked(Ok(Some(Home {
        vault: VAULT.to_owned(),
        ..home
    }))));
    screen
}

/// orchard with its apps tally and lantern, the volume data1 on it, and the Cloudflare item.
pub(super) fn orchard() -> Home {
    Home {
        servers: vec![server(
            "orchard",
            vec![
                app("tally", "private  tally.example-tailnet.ts.net", 18080),
                app("lantern", "public   lantern.example.test", 18081),
            ],
        )],
        volumes: vec![volume("data1", 40, Performance, Some("orchard"))],
        cloudflare_item: true,
        ..Home::default()
    }
}

/// The page of `orchard()` with the mark on orchard.
pub(super) fn orchard_page() -> String {
    let rule = rule();
    page(
        &[
            HEADER,
            &rule,
            HEAD,
            "> orchard           sgp 2 GB                                         offline",
            "",
            "   ├ tally          private  tally.example-tailnet.ts.net 18080",
            "   └ lantern        public   lantern.example.test         18081",
            "",
            VOLUMES_HEAD,
            "  data1             40 GB     performance   orchard",
            "",
            "  CLOUDFLARE        token in 1Password",
        ],
        BAR_WITH_ROWS,
    )
}

#[test]
fn the_cloud_tab_shows_its_servers_with_their_profiles_and_apps_its_volumes_and_the_cloudflare_row()
{
    assert_eq!(text(&shown(orchard())), orchard_page());
}

/// The Home the store gives for one volume, data1 (40 GB, performance, sgp), recorded on the
/// instance `id` with no server name.
pub(super) fn on_instance_only(id: &str) -> Home {
    let record = serde_json::json!({"region": "sgp", "size_gb": 40, "kind": "performance",
                                    "mount_id": "data1", "instance": id});
    let row = drydock::store::VolumeRow {
        record: serde_json::from_value(record).unwrap(),
        state_serial: 1,
        state_lineage: "l".to_owned(),
        version: 1,
        state: None,
        attached_serial: None,
    };
    let snapshot = drydock::store::Snapshot {
        settings: None,
        servers: Default::default(),
        volumes: [(
            drydock_core::types::VolumeName::try_from("data1".to_owned()).unwrap(),
            row,
        )]
        .into(),
        cloudflare_item: false,
        kept_tokens: Default::default(),
        login_notes: Default::default(),
    };
    Home::from_snapshot(&snapshot, VAULT)
}

#[test]
fn a_volume_recorded_on_an_instance_with_no_server_name_reads_instance_and_the_start_of_its_id() {
    for (id, shown_id) in [
        ("inst-1", "inst-1"),
        ("12345678", "12345678"),
        ("0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9", "0a1b2c3d…"),
    ] {
        let screen = shown(on_instance_only(id));

        assert_eq!(
            rows(&screen, 80, 24)[6],
            format!("  data1             40 GB     performance   instance {shown_id}")
        );
    }
}

#[test]
fn the_grow_form_shows_the_instance_id_as_the_store_has_it_not_as_the_table_cuts_it() {
    let mut screen = shown(on_instance_only("0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9"));

    screen.key(key(crossterm::event::KeyCode::Down));
    screen.key(press('g'));

    assert!(
        text(&screen).contains("on instance 0a1b2c3d-"),
        "{}",
        text(&screen)
    );
}

#[test]
fn a_note_is_shown_under_the_cloudflare_row_and_wrapped_at_76_characters() {
    let noted = |note: &str| {
        let screen = shown(Home {
            note: Some(note.to_owned()),
            ..Home::default()
        });
        rows(&screen, 80, 24)
    };

    let short = noted("step 3 failed: boom");
    let long = noted(&["word"; 20].join(" "));

    assert_eq!(short[8], "  CLOUDFLARE        no token");
    assert_eq!(short[9], "");
    assert_eq!(short[10], "  step 3 failed: boom");
    assert_eq!(short[11], "");
    assert_eq!(long[10], format!("  {}", ["word"; 15].join(" ")));
    assert_eq!(long[11], format!("  {}", ["word"; 5].join(" ")));
}

#[test]
fn a_cell_wider_than_its_column_is_cut_with_an_ellipsis() {
    let screen = home(vec![server("a-very-long-server-name", vec![])]);

    assert_eq!(
        rows(&screen, 80, 24)[3],
        format!("> a-very-long-serv… {:<38}{:<11}offline", "sgp 2 GB", "")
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
fn a_taller_terminal_puts_the_rule_and_the_bar_on_its_last_rows_and_a_wider_one_adds_no_column() {
    let mut new_server = shown(orchard());
    new_server.key(press('n'));
    let pages = [
        ("cloud", shown(orchard())),
        ("unlock", unlock()),
        ("new server", new_server),
    ];

    for (case, screen) in pages {
        let small = rows(&screen, 80, 24);

        let big = rows(&screen, 100, 30);

        assert_eq!(big[..22], small[..22], "{case}");
        assert!(big[22..28].iter().all(String::is_empty), "{case}");
        assert_eq!(big[28..], small[22..], "{case}");
    }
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

// orchard with `apps` apps (a table of apps + 2 rows) and `volumes` free volumes v01, v02, ….
fn crowded(apps: u32, volumes: u32, note: Option<&str>) -> Screen {
    let apps = (1..=apps)
        .map(|n| app(&format!("a{n:02}"), "public   x.example.test", 18080))
        .collect();
    shown(Home {
        servers: vec![server("orchard", apps)],
        volumes: (1..=volumes)
            .map(|n| volume(&format!("v{n:02}"), 10, Standard, None))
            .collect(),
        note: note.map(str::to_owned),
        ..Home::default()
    })
}

// The last server row and the last volume row drawn, between the heads and the blank rows.
fn table_ends(shown: &[String]) -> (String, String) {
    let volumes_head = shown.iter().position(|row| row == VOLUMES_HEAD).unwrap();
    let cloudflare = shown
        .iter()
        .position(|row| row.contains("CLOUDFLARE"))
        .unwrap();
    (
        shown[volumes_head - 2].clone(),
        shown[cloudflare - 2].clone(),
    )
}

#[test]
fn the_servers_and_the_volumes_share_the_rows_the_height_leaves_and_count_what_does_not_fit() {
    let two_lines = ["word"; 20].join(" ");
    // (case, apps, volumes, note, height, the server table's last row, the volume table's)
    let table = [
        (
            "servers alone over the room",
            13,
            0,
            None,
            24,
            "  … 2 more rows",
            "  No volumes yet.",
        ),
        (
            "volumes fill what the servers leave",
            1,
            10,
            None,
            24,
            "   └ a01            public   x.example.test               18080",
            "  v10               10 GB     standard      free",
        ),
        (
            "both over, the volumes keep four",
            13,
            10,
            None,
            24,
            "  … 5 more rows",
            "  … 7 more rows",
        ),
        (
            "a note takes its rows from the servers",
            13,
            10,
            Some("step 3 failed: boom"),
            24,
            "  … 7 more rows",
            "  … 7 more rows",
        ),
        (
            "a note takes a row for each line it wraps to",
            13,
            10,
            Some(two_lines.as_str()),
            24,
            "  … 8 more rows",
            "  … 7 more rows",
        ),
        (
            "a taller terminal shows them all",
            13,
            10,
            None,
            40,
            "   └ a13            public   x.example.test               18080",
            "  v10               10 GB     standard      free",
        ),
    ];

    for (case, apps, volumes, note, height, servers_end, volumes_end) in table {
        let shown = rows(&crowded(apps, volumes, note), 80, height);

        assert_eq!(
            table_ends(&shown),
            (servers_end.to_owned(), volumes_end.to_owned()),
            "{case}"
        );
        assert_eq!(shown[usize::from(height) - 2], rule(), "{case}");
    }
}

#[test]
fn a_marked_volume_past_the_rows_shown_is_kept_in_view() {
    let mut screen = crowded(13, 10, None);
    // orchard, its 13 apps, then the volumes to v10.
    for _ in 0..23 {
        screen.key(key(KeyCode::Down));
    }

    let shown = rows(&screen, 80, 24);

    let volumes_head = shown.iter().position(|row| row == VOLUMES_HEAD).unwrap();
    assert_eq!(
        shown[volumes_head + 1..volumes_head + 5],
        [
            "  v08               10 GB     standard      free",
            "  v09               10 GB     standard      free",
            "> v10               10 GB     standard      free",
            "  … 7 more rows (7 above, 0 below)",
        ]
    );
}

#[test]
fn a_note_longer_than_the_rows_left_is_cut_with_an_ellipsis_and_the_servers_keep_three_rows() {
    let long = ["word"; 150].join(" ");

    let shown = rows(&crowded(13, 10, Some(&long)), 80, 24);

    assert_eq!(
        table_ends(&shown),
        ("  … 13 more rows".to_owned(), "  … 7 more rows".to_owned())
    );
    assert_eq!(shown[21], format!("  {} …", ["word"; 15].join(" ")));
    assert_eq!(shown[22], rule());
}

#[test]
fn a_vault_name_too_long_for_the_header_is_cut_with_an_ellipsis() {
    let long = || Home {
        vault: "v".repeat(60),
        ..Home::default()
    };
    let mut screen = Screen::new(long());
    screen.on(Msg::Unlocked(Ok(Some(long()))));

    assert_eq!(
        rows(&screen, 80, 24)[0],
        format!(" drydock    [Cloud]   Local vault {}…", "v".repeat(44))
    );
}
