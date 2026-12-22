//! Block-storage volumes on the screens: Home's VOLUME table.

use drydock::screen::{Home, Screen, ServerRow, VolumeRow};
use drydock_core::types::VolumeKind::{self, Performance, Standard};

use super::home::{self, BAR_WITH_ROWS, HEAD, HEADER};
use super::*;

fn volume(name: &str, size_gb: u32, kind: VolumeKind, server: Option<&str>) -> VolumeRow {
    VolumeRow {
        name: name.to_owned(),
        region: "sgp".to_owned(),
        size_gb,
        kind,
        server: server.map(str::to_owned),
    }
}

fn home_with(servers: Vec<ServerRow>, volumes: Vec<VolumeRow>) -> Screen {
    let mut screen = Screen::new(Home::default());
    screen.on(Msg::Unlocked(Ok(Some(Home {
        vault: VAULT.to_owned(),
        servers,
        volumes,
        ..Home::default()
    }))));
    screen
}

#[test]
fn home_lists_a_held_and_a_free_volume_under_the_servers_with_size_kind_and_server_or_free() {
    let tally = home::app("tally", "private  tally.example-tailnet.ts.net", 18080);
    let screen = home_with(
        vec![home::server("orchard", "machine ok", vec![tally])],
        vec![
            volume("pgdata", 40, Performance, Some("orchard")),
            volume("scratch", 100, Standard, None),
        ],
    );

    let rule = rule();
    let expected = page(
        &[
            HEADER,
            &rule,
            HEAD,
            "> orchard           sgp 2 GB                                         machine ok",
            "   └ tally          private  tally.example-tailnet.ts.net 18080      ok",
            "",
            "  VOLUME            SIZE      KIND         SERVER",
            "  pgdata            40 GB     performance  orchard",
            "  scratch           100 GB    standard     free",
        ],
        BAR_WITH_ROWS,
    );
    assert_eq!(text(&screen), expected);
}

#[test]
fn a_volume_name_or_a_server_name_wider_than_its_column_is_cut_with_an_ellipsis() {
    let long_server = "s".repeat(50);
    let screen = home_with(
        vec![],
        vec![
            volume("a-very-long-volume-name-here", 40, Performance, None),
            volume("pgdata", 40, Performance, Some(&long_server)),
        ],
    );

    let shown = rows(&screen, 80, 24);

    assert_eq!(shown[6], "  a-very-long-volu… 40 GB     performance  free");
    assert_eq!(
        shown[7],
        format!(
            "  pgdata            40 GB     performance  {}…",
            "s".repeat(36)
        )
    );
}

fn vols(count: u32) -> Vec<VolumeRow> {
    (0..count)
        .map(|i| volume(&format!("vol{i}"), 10, Standard, None))
        .collect()
}

#[test]
fn four_volumes_are_all_listed_and_none_is_counted_as_more() {
    let screen = home_with(vec![], vols(4));

    let shown = rows(&screen, 80, 24);

    assert_eq!(shown[9], "  vol3              10 GB     standard     free");
    assert_eq!(shown[10], "");
}

#[test]
fn a_note_keeps_its_place_on_the_page_under_the_servers_and_the_volumes() {
    let servers = (0..11)
        .map(|i| home::server(&format!("srv{i:02}"), "ok", vec![]))
        .collect();
    let mut screen = Screen::new(Home::default());
    screen.on(Msg::Unlocked(Ok(Some(Home {
        vault: VAULT.to_owned(),
        servers,
        volumes: vols(5),
        note: Some("step 3 failed: boom".to_owned()),
        ..Home::default()
    }))));

    assert_eq!(rows(&screen, 80, 24)[21], "  step 3 failed: boom");
}

#[test]
fn servers_past_the_room_the_volumes_leave_and_volumes_past_the_fourth_are_counted() {
    let servers = (0..14)
        .map(|i| home::server(&format!("srv{i:02}"), "ok", vec![]))
        .collect();
    let volumes = (0..6)
        .map(|i| volume(&format!("vol{i}"), 10 + i, Standard, None))
        .collect();
    let screen = home_with(servers, volumes);

    let shown = rows(&screen, 80, 24);

    assert_eq!(
        shown[13],
        "  srv10             sgp 2 GB                                         ok"
    );
    assert_eq!(shown[14], "  … 3 more rows");
    assert_eq!(shown[15], "");
    assert_eq!(
        shown[16],
        "  VOLUME            SIZE      KIND         SERVER"
    );
    assert_eq!(shown[17], "  vol0              10 GB     standard     free");
    assert_eq!(shown[20], "  vol3              13 GB     standard     free");
    assert_eq!(shown[21], "  … 2 more volumes");
    assert_eq!(shown[22], rule());
}
