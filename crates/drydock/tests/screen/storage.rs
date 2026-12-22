//! Block-storage volumes on the screens: Home's VOLUME table, the New server form's Storage row
//! and `P` on a destroy review.

use drydock::engine::Action;
use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::{Account, Plan, StorageChoice, Verb};
use drydock::model::Defaults;
use drydock::screen::{Home, Screen, ServerRow, Step, VolumeRow};
use drydock_core::types::VolumeKind::{self, Performance, Standard};
use drydock_core::types::{ServerName, VendorWord, VolumeName};

use super::home::{self, BAR_WITH_ROWS, HEAD, HEADER};
use super::new_server::plan_step;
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
            "                    profiles: base, private",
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
        "  srv05             sgp 2 GB                                         ok"
    );
    assert_eq!(shown[14], "  … 17 more rows");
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

// The server orchard with its volume pgdata, and harbor with none: the mark starts on orchard.
fn home_with_a_volume() -> Home {
    Home {
        vault: VAULT.to_owned(),
        servers: vec![
            home::server("orchard", "machine ok", vec![]),
            home::server("harbor", "machine ok", vec![]),
        ],
        volumes: vec![volume("pgdata", 40, Performance, Some("orchard"))],
        ..Home::default()
    }
}

fn destroy_plan() -> Plan {
    Plan {
        title: "Remove server orchard (sgp, vc2-1c-2gb)".to_owned(),
        steps: vec![plan_step(
            Account::Vultr,
            Verb::Remove,
            "server orchard (add 0, change 0, destroy 2)",
            None,
        )],
    }
}

// The same destroy with the purge: the removal of the volume at Vultr is a row of the plan.
fn purge_plan_of(volume: &str) -> Plan {
    let mut plan = destroy_plan();
    plan.steps.push(plan_step(
        Account::Vultr,
        Verb::Remove,
        &format!("volume: {volume} (40 GB, performance)"),
        None,
    ));
    plan
}

fn purge_plan() -> Plan {
    purge_plan_of("pgdata")
}

// `D` on the first server of `home`, and the engine's plan heard.
fn destroy_review(home: Home) -> Screen {
    let mut screen = unlock();
    screen.on(Msg::Unlocked(Ok(Some(home))));
    assert!(matches!(screen.key(press('D')), Step::PlanServer(_)));
    screen.on(Msg::ServerPlanned(Ok(destroy_plan())));
    screen
}

fn destroy_page(purged: bool, note: &[&str], bar: &str) -> String {
    let rule = rule();
    let header = if purged {
        format!(
            " drydock ─ destroy \"orchard\" ─ plan{}2 steps",
            " ".repeat(37)
        )
    } else {
        format!(
            " drydock ─ destroy \"orchard\" ─ plan{}1 step",
            " ".repeat(38)
        )
    };
    let mut top = vec![
        header.as_str(),
        &rule,
        "  Remove server orchard (sgp, vc2-1c-2gb)",
        "",
        "  1.  Vultr      remove   server orchard (add 0, change 0, destroy 2)",
    ];
    if purged {
        top.push("  2.  Vultr      remove   volume: pgdata (40 GB, performance)");
    }
    top.push("");
    top.extend(note);
    top.extend(["", "  Writes to 1Password: 0"]);
    page(&top, bar)
}

#[test]
fn the_destroy_of_a_server_with_a_volume_says_the_volume_is_kept_and_offers_p() {
    let screen = destroy_review(home_with_a_volume());

    assert_eq!(
        text(&screen),
        destroy_page(
            false,
            &[
                "  Kept: volume pgdata (40 GB, performance), now free. storage attach puts it",
                "  on another server; storage destroy removes it.",
            ],
            "Type the name, then Enter: _   P delete its volume too   Esc cancel",
        )
    );
}

#[test]
fn p_plans_the_destroy_again_with_the_purge_and_says_the_volume_is_deleted() {
    let mut screen = destroy_review(home_with_a_volume());

    let step = screen.key(press('P'));
    let planning = text(&screen);
    screen.on(Msg::ServerPlanned(Ok(purge_plan())));

    let Step::PlanServer(action) = step else {
        panic!("{step:?}")
    };
    assert_eq!(
        action,
        Action::Destroy {
            name: ServerName::try_from("orchard".to_owned()).unwrap(),
            purge: true
        }
    );
    assert!(
        planning.contains("Reading 1Password and the accounts"),
        "{planning}"
    );
    assert_eq!(
        text(&screen),
        destroy_page(
            true,
            &[
                "  Deleted: volume pgdata (40 GB, performance) and all data on it. This cannot",
                "  be undone.",
            ],
            "Type orchard to remove it: _   P keep its volume   Esc cancel",
        )
    );
}

#[test]
fn p_again_plans_the_destroy_that_keeps_the_volume() {
    let mut screen = purging_review();

    let step = screen.key(press('P'));

    let Step::PlanServer(action) = step else {
        panic!("{step:?}")
    };
    assert!(
        matches!(action, Action::Destroy { purge: false, .. }),
        "{action:?}"
    );
}

#[test]
fn p_on_the_destroy_of_a_server_without_a_volume_does_nothing_and_is_not_offered() {
    // Orchard holds pgdata; harbor, the server destroyed, holds none.
    let mut screen = unlock();
    screen.on(Msg::Unlocked(Ok(Some(home_with_a_volume()))));
    screen.key(key(KeyCode::Down));
    assert!(matches!(screen.key(press('D')), Step::PlanServer(_)));
    screen.on(Msg::ServerPlanned(Ok(destroy_plan())));
    let before = text(&screen);

    let step = screen.key(press('P'));

    assert!(is_stay(step));
    assert!(!before.contains("volume"), "{before}");
    assert!(
        before.ends_with("Type the name, then Enter: _   Esc cancel"),
        "{before}"
    );
}

#[test]
fn p_before_the_plan_has_come_does_nothing() {
    let mut screen = unlock();
    screen.on(Msg::Unlocked(Ok(Some(home_with_a_volume()))));
    assert!(matches!(screen.key(press('D')), Step::PlanServer(_)));

    let step = screen.key(press('P'));

    assert!(is_stay(step));
}

#[test]
fn the_help_page_of_a_destroy_with_a_volume_says_what_p_does_now() {
    let mut screen = destroy_review(home_with_a_volume());
    screen.key(press('?'));
    let keeping = text(&screen);
    let keeping_rows = rows(&screen, 80, 24);
    screen.key(press('x'));
    screen.key(press('P'));
    screen.on(Msg::ServerPlanned(Ok(purge_plan())));
    screen.key(press('?'));
    let purging = text(&screen);
    let purging_rows = rows(&screen, 80, 24);

    let (enter, p) = (
        keeping.find("Enter").unwrap(),
        keeping.find("plan the destroy that deletes").unwrap(),
    );
    assert!(enter < p, "{keeping}");
    assert!(
        keeping.contains("plan the destroy that deletes its volume and all data on it too"),
        "{keeping}"
    );
    assert!(
        purging.contains("plan the destroy that keeps its volume again"),
        "{purging}"
    );
    // Whole rows: the page does not wrap, and a row past 80 columns is cut.
    let has = |rows: &[String], row: &str| rows.iter().any(|r| r.trim_end() == row);
    assert!(
        has(
            &keeping_rows,
            "  Enter        do the plan: the server's name"
        ),
        "{keeping}"
    );
    assert!(
        has(
            &purging_rows,
            "  Enter        do the plan: the server's name, then the volume's name"
        ),
        "{purging}"
    );
}

#[test]
fn r_after_a_failed_destroy_keeps_the_volume_note_and_p() {
    for (case, pressed_p, note, ask) in [
        (
            "keeping",
            false,
            "  Kept: volume pgdata (40 GB, performance), now free.",
            "Type the name, then Enter:",
        ),
        (
            "purging",
            true,
            "  Deleted: volume pgdata (40 GB, performance) and all data",
            "Type orchard to remove it:",
        ),
    ] {
        let plan = || {
            if pressed_p {
                purge_plan()
            } else {
                destroy_plan()
            }
        };
        let mut screen = destroy_review(home_with_a_volume());
        if pressed_p {
            screen.key(press('P'));
            screen.on(Msg::ServerPlanned(Ok(plan())));
        }
        type_text(&mut screen, "orchard");
        screen.key(key(KeyCode::Enter));
        if pressed_p {
            type_text(&mut screen, "pgdata");
            screen.key(key(KeyCode::Enter));
        }
        for event in [
            Event::StepStarted { step: 0 },
            Event::StepDone { step: 0 },
            Event::Finished {
                ending: Ending::Failed,
            },
        ] {
            screen.on(Msg::Progress(event));
        }
        screen.on(Msg::Ran(Ok(home_with_a_volume())));

        screen.key(press('r'));
        screen.on(Msg::ServerPlanned(Ok(plan())));

        let shown = text(&screen);
        assert!(shown.contains(note), "{case}: {shown}");
        assert!(shown.contains("   P "), "{case}: {shown}");
        assert!(shown.contains(ask), "{case}: {shown}");
    }
}

fn purging_review() -> Screen {
    purging_review_of(home_with_a_volume())
}

fn purging_review_of(home: Home) -> Screen {
    let deleted = home.volumes[0].name.clone();
    let mut screen = destroy_review(home);
    screen.key(press('P'));
    screen.on(Msg::ServerPlanned(Ok(purge_plan_of(&deleted))));
    screen
}

fn bar(screen: &Screen) -> String {
    rows(screen, 80, 24).pop().unwrap().trim().to_owned()
}

fn entered(screen: &mut Screen, name: &str) -> Step {
    type_text(screen, name);
    screen.key(key(KeyCode::Enter))
}

#[test]
fn a_purge_asks_the_volumes_name_after_the_servers_and_runs_only_after_both() {
    let mut screen = purging_review();

    let first = entered(&mut screen, "orchard");
    let asking = bar(&screen);
    let last = entered(&mut screen, "pgdata");

    assert!(is_stay(first));
    assert_eq!(
        asking,
        "Type pgdata to delete the volume and all data on it: _   Esc cancel"
    );
    assert!(
        matches!(last, Step::Run(Action::Destroy { purge: true, .. }, _)),
        "{last:?}"
    );
}

#[test]
fn a_wrong_name_at_either_stage_is_refused_and_asked_again_at_that_stage() {
    let mut screen = purging_review();

    assert!(is_stay(entered(&mut screen, "pgdata")));
    let server_stage = bar(&screen);
    assert!(is_stay(entered(&mut screen, "orchard")));
    let volume_stage = entered(&mut screen, "orchard");
    let refused = bar(&screen);
    let last = entered(&mut screen, "pgdata");

    assert_eq!(
        server_stage,
        "That is not the name; type it again: _   P keep its volume   Esc cancel"
    );
    assert!(is_stay(volume_stage));
    assert_eq!(
        refused,
        "That is not the name; type it again: _   P keep its volume   Esc cancel"
    );
    assert!(matches!(last, Step::Run(..)), "{last:?}");
}

#[test]
fn p_at_the_volumes_name_plans_the_destroy_again_from_the_servers_name() {
    let mut screen = purging_review();
    entered(&mut screen, "orchard");

    let keep = screen.key(press('P'));
    screen.on(Msg::ServerPlanned(Ok(destroy_plan())));
    let keeping = bar(&screen);
    screen.key(press('P'));
    screen.on(Msg::ServerPlanned(Ok(purge_plan())));

    assert!(
        matches!(keep, Step::PlanServer(Action::Destroy { purge: false, .. })),
        "{keep:?}"
    );
    assert_eq!(
        keeping,
        "Type the name, then Enter: _   P delete its volume too   Esc cancel"
    );
    assert_eq!(
        bar(&screen),
        "Type orchard to remove it: _   P keep its volume   Esc cancel"
    );
}

#[test]
fn a_destroy_that_keeps_the_volume_runs_on_the_servers_name_alone() {
    let mut screen = destroy_review(home_with_a_volume());

    let step = entered(&mut screen, "orchard");

    assert!(matches!(step, Step::Run(..)), "{step:?}");
}

#[test]
fn the_name_bars_keep_the_typed_name_in_view_whatever_the_names_are() {
    let (long_server, long_volume) = ("s".repeat(31), "v".repeat(32));
    for (server, volume_name, asking_server, asking_volume) in [
        (
            "orchard".to_owned(),
            "orchard-data".to_owned(),
            "Type orchard to remove it: orchard_   P keep its volume   Esc cancel".to_owned(),
            "Type orchard-data to delete the volume and all data on it: orchard-data_".to_owned(),
        ),
        (
            long_server.clone(),
            long_volume.clone(),
            format!("Type the server's name: {long_server}_   Esc cancel"),
            format!("Type the volume's name: {long_volume}_   Esc cancel"),
        ),
    ] {
        let home = Home {
            vault: VAULT.to_owned(),
            servers: vec![home::server(&server, "machine ok", vec![])],
            volumes: vec![volume(&volume_name, 40, Performance, Some(&server))],
            ..Home::default()
        };
        let mut screen = purging_review_of(home);

        type_text(&mut screen, &server);
        let at_server = bar(&screen);
        screen.key(key(KeyCode::Enter));
        type_text(&mut screen, &volume_name);
        let at_volume = bar(&screen);

        assert_eq!(at_server, asking_server);
        assert_eq!(at_volume, asking_volume);
    }
}

#[test]
fn the_volume_asked_is_the_one_the_plan_deletes_whatever_home_lists() {
    let mut screen = destroy_review(home_with_a_volume());
    screen.key(press('P'));
    screen.on(Msg::ServerPlanned(Ok(purge_plan_of("other"))));
    let shown = text(&screen);
    entered(&mut screen, "orchard");
    let asking = bar(&screen);

    let wrong = entered(&mut screen, "pgdata");
    let last = entered(&mut screen, "other");

    assert_eq!(
        asking,
        "Type other to delete the volume and all data on it: _   Esc cancel"
    );
    assert!(is_stay(wrong));
    assert!(matches!(last, Step::Run(..)), "{last:?}");
    assert!(
        shown.contains("  Deleted: volume other and all data on it. This cannot be undone."),
        "{shown}"
    );
}

#[test]
fn r_after_a_failed_purge_asks_both_names_again_when_home_now_lists_the_volume_free() {
    let mut screen = purging_review();
    entered(&mut screen, "orchard");
    entered(&mut screen, "pgdata");
    for event in [
        Event::StepStarted { step: 0 },
        Event::StepDone { step: 0 },
        Event::Finished {
            ending: Ending::Failed,
        },
    ] {
        screen.on(Msg::Progress(event));
    }
    let freed = Home {
        volumes: vec![volume("pgdata", 40, Performance, None)],
        ..home_with_a_volume()
    };
    screen.on(Msg::Ran(Ok(freed)));

    screen.key(press('r'));
    screen.on(Msg::ServerPlanned(Ok(purge_plan())));
    let at_server = bar(&screen);
    let shown = text(&screen);
    entered(&mut screen, "orchard");
    let at_volume = bar(&screen);

    assert_eq!(at_server, "Type orchard to remove it: _   Esc cancel");
    assert!(
        shown.contains("  Deleted: volume pgdata and all data on it. This cannot be undone."),
        "{shown}"
    );
    assert_eq!(
        at_volume,
        "Type pgdata to delete the volume and all data on it: _   Esc cancel"
    );
}

#[test]
fn a_purge_whose_plan_deletes_no_volume_asks_only_the_servers_name() {
    let mut screen = destroy_review(home_with_a_volume());
    screen.key(press('P'));
    screen.on(Msg::ServerPlanned(Ok(destroy_plan())));
    let asking = bar(&screen);
    let shown = text(&screen);
    screen.key(press('?'));
    let helped = rows(&screen, 80, 24);
    screen.key(press('x'));

    let step = entered(&mut screen, "orchard");

    assert_eq!(
        asking,
        "Type the name, then Enter: _   P keep its volume   Esc cancel"
    );
    assert!(
        helped
            .iter()
            .any(|row| row.trim_end() == "  Enter        do the plan: the server's name"),
        "{helped:?}"
    );
    assert!(
        shown.contains("  Kept: volume pgdata (40 GB, performance), now free."),
        "{shown}"
    );
    assert!(
        matches!(step, Step::Run(Action::Destroy { purge: true, .. }, _)),
        "{step:?}"
    );
}

fn volumes() -> Vec<VolumeRow> {
    vec![
        volume("scratch", 100, Standard, None),
        volume("pgdata", 40, Performance, Some("web")),
        VolumeRow {
            region: "ewr".to_owned(),
            ..volume("spare", 20, Performance, None)
        },
        volume("data2", 25, Performance, None),
    ]
}

// The New server form of a Home whose settings default to sgp, with the name orchard typed and
// the Storage row in focus.
fn form_over(volumes: Vec<VolumeRow>) -> Screen {
    let word = |w: &str| VendorWord::try_from(w.to_owned()).unwrap();
    let mut screen = unlock();
    screen.on(Msg::Unlocked(Ok(Some(Home {
        vault: VAULT.to_owned(),
        volumes,
        defaults: Some(Defaults {
            region: word("sgp"),
            size: word("vc2-1c-2gb"),
        }),
        ..Home::default()
    }))));
    assert!(is_stay(screen.key(press('n'))));
    type_text(&mut screen, "orchard");
    for _ in 0..3 {
        screen.key(key(KeyCode::Tab));
    }
    screen
}

fn storage_row(screen: &Screen) -> String {
    rows(screen, 80, 24)[5].clone()
}

fn pressed(screen: &mut Screen, code: KeyCode, times: usize) {
    for _ in 0..times {
        screen.key(key(code));
    }
}

#[test]
fn the_form_has_a_storage_row_after_size_that_starts_off() {
    let screen = form_over(volumes());

    let rule = rule();
    assert_eq!(
        text(&screen),
        page(
            &[
                " drydock ─ new server",
                &rule,
                "  Name      orchard",
                "  Region    sgp",
                "  Size      vc2-1c-2gb",
                "  Storage   off",
            ],
            "Tab next field   Space/←/→ pick   Enter review   Esc cancel",
        )
    );
}

#[test]
fn space_cycles_off_new_performance_new_standard_and_each_free_volume_of_the_region() {
    let mut screen = form_over(volumes());

    let mut seen = Vec::new();
    for _ in 0..5 {
        screen.key(press(' '));
        seen.push(storage_row(&screen));
    }

    assert_eq!(
        seen,
        [
            "  Storage   new: 40 GB performance",
            "  Storage   new: 40 GB standard",
            "  Storage   use: scratch (100 GB standard)",
            "  Storage   use: data2 (25 GB performance)",
            "  Storage   off",
        ]
    );
}

#[test]
fn the_arrows_pick_forward_and_back_round_the_choices() {
    let mut screen = form_over(volumes());

    screen.key(key(KeyCode::Left));
    let back = storage_row(&screen);
    screen.key(key(KeyCode::Right));

    assert_eq!(back, "  Storage   use: data2 (25 GB performance)");
    assert_eq!(storage_row(&screen), "  Storage   off");
}

#[test]
fn only_the_free_volumes_of_the_region_typed_are_offered() {
    let mut screen = form_over(volumes());
    pressed(&mut screen, KeyCode::BackTab, 2);
    pressed(&mut screen, KeyCode::Backspace, 3);
    type_text(&mut screen, "ewr");
    pressed(&mut screen, KeyCode::Tab, 2);

    pressed(&mut screen, KeyCode::Right, 3);

    assert_eq!(
        storage_row(&screen),
        "  Storage   use: spare (20 GB performance)"
    );
}

#[test]
fn a_volume_chosen_is_off_again_when_the_region_changes_to_one_it_is_not_in() {
    let mut screen = form_over(volumes());
    pressed(&mut screen, KeyCode::Right, 3);
    assert_eq!(
        storage_row(&screen),
        "  Storage   use: scratch (100 GB standard)"
    );

    pressed(&mut screen, KeyCode::BackTab, 2);
    type_text(&mut screen, "x");

    assert_eq!(storage_row(&screen), "  Storage   off");
}

#[test]
fn digits_typed_on_a_new_choice_set_its_size_and_backspace_takes_one_away() {
    let mut screen = form_over(volumes());
    screen.key(press(' '));

    pressed(&mut screen, KeyCode::Backspace, 2);
    let emptied = storage_row(&screen);
    type_text(&mut screen, "25");
    screen.key(press(' '));

    assert_eq!(emptied, "  Storage   new: _ GB performance");
    assert_eq!(storage_row(&screen), "  Storage   new: 25 GB standard");
}

#[test]
fn a_new_choice_names_its_digits_in_the_bar() {
    let mut screen = form_over(volumes());

    screen.key(press(' '));

    let bar = rows(&screen, 80, 24).pop().unwrap();
    assert_eq!(
        bar.trim(),
        "Tab next field   Space/←/→ pick   0-9 size in GB   Enter review   Esc cancel"
    );
}

#[test]
fn a_size_is_typed_with_at_most_nine_digits() {
    let mut screen = form_over(volumes());
    screen.key(press(' '));
    pressed(&mut screen, KeyCode::Backspace, 2);

    type_text(&mut screen, "9999999999");

    assert_eq!(
        storage_row(&screen),
        "  Storage   new: 999999999 GB performance"
    );
}

#[test]
fn a_free_volume_is_offered_when_the_region_is_left_empty_for_the_settings_default() {
    let mut screen = form_over(volumes());
    pressed(&mut screen, KeyCode::BackTab, 2);
    pressed(&mut screen, KeyCode::Backspace, 3);
    pressed(&mut screen, KeyCode::Tab, 2);

    pressed(&mut screen, KeyCode::Right, 3);

    assert_eq!(
        storage_row(&screen),
        "  Storage   use: scratch (100 GB standard)"
    );
}

#[test]
fn enter_after_the_region_changed_away_from_a_chosen_volume_submits_no_storage() {
    let mut screen = form_over(volumes());
    pressed(&mut screen, KeyCode::Right, 3);
    pressed(&mut screen, KeyCode::BackTab, 2);
    type_text(&mut screen, "x");

    let step = screen.key(key(KeyCode::Enter));

    let Step::PlanServer(Action::New {
        region, storage, ..
    }) = step
    else {
        panic!("{step:?}")
    };
    assert_eq!(region.map(|r| r.to_string()), Some("sgpx".to_owned()));
    assert_eq!(storage, None);
}

#[test]
fn space_and_the_arrows_with_control_or_alt_held_pick_nothing() {
    let mut screen = form_over(volumes());

    screen.key(ctrl(' '));
    screen.key(KeyEvent::new(KeyCode::Right, KeyModifiers::ALT));
    screen.key(KeyEvent::new(KeyCode::Left, KeyModifiers::CONTROL));

    assert_eq!(storage_row(&screen), "  Storage   off");
}

#[test]
fn digits_and_letters_typed_with_no_new_volume_chosen_change_nothing() {
    let mut screen = form_over(volumes());

    type_text(&mut screen, "7x");
    let off = storage_row(&screen);
    pressed(&mut screen, KeyCode::Right, 3);
    type_text(&mut screen, "7x");

    assert_eq!(off, "  Storage   off");
    assert_eq!(
        storage_row(&screen),
        "  Storage   use: scratch (100 GB standard)"
    );
}

fn new_server(storage: Option<StorageChoice>) -> Action {
    Action::New {
        name: ServerName::try_from("orchard".to_owned()).unwrap(),
        region: None,
        size: None,
        storage,
        profiles: None,
        packages: None,
    }
}

#[test]
fn enter_submits_the_choice_with_the_servers_name_region_and_size() {
    let existing = |name: &str| {
        Some(StorageChoice::Existing(
            VolumeName::try_from(name.to_owned()).unwrap(),
        ))
    };
    let new = |size_gb, kind| Some(StorageChoice::New { size_gb, kind });
    // The keys pressed on the Storage row, and what Enter then asks for.
    let cases: [(&[KeyCode], Option<StorageChoice>); 6] = [
        (&[], None),
        (
            &[
                KeyCode::Right,
                KeyCode::Backspace,
                KeyCode::Backspace,
                KeyCode::Char('1'),
                KeyCode::Char('0'),
            ],
            new(10, Performance),
        ),
        (&[KeyCode::Right], new(40, Performance)),
        (&[KeyCode::Right, KeyCode::Right], new(40, Standard)),
        (
            &[
                KeyCode::Right,
                KeyCode::Backspace,
                KeyCode::Char('5'),
                KeyCode::Char('0'),
            ],
            new(450, Performance),
        ),
        (
            &[
                KeyCode::Right,
                KeyCode::Right,
                KeyCode::Right,
                KeyCode::Right,
            ],
            existing("data2"),
        ),
    ];
    for (keys, asked) in cases {
        let mut screen = form_over(volumes());
        for code in keys {
            screen.key(key(*code));
        }

        let step = screen.key(key(KeyCode::Enter));

        let Step::PlanServer(action) = step else {
            panic!("{step:?} after {keys:?}")
        };
        assert_eq!(action, new_server(asked), "after {keys:?}");
    }
}

#[test]
fn a_new_volume_of_less_than_ten_gb_is_refused_on_the_storage_row() {
    for typed in ["", "9"] {
        let mut screen = form_over(volumes());
        screen.key(press(' '));
        pressed(&mut screen, KeyCode::Backspace, 2);
        type_text(&mut screen, typed);

        let step = screen.key(key(KeyCode::Enter));

        assert!(is_stay(step));
        let shown = rows(&screen, 80, 24);
        assert_eq!(
            shown[7], "  Storage: a new volume is 10 GB or more",
            "typed {typed:?}"
        );
    }
}
