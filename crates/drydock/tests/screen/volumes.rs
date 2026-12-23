//! A volume's actions from its row on Home: the forms of a new volume, an attach and a grow, a
//! volume's destroy, and the plan and run pages that follow them.

use crossterm::event::KeyCode;
use drydock::engine::VolumeAction;
use drydock::engine::event::Ending;
use drydock::engine::plan::{Account, Plan, Step as PlanStep, Verb};
use drydock::model::Defaults;
use drydock::screen::{Home, Msg, Screen, Selected, Step};
use drydock_core::error::Error;
use drydock_core::types::VolumeKind::{Performance, Standard};
use drydock_core::types::{ServerName, VendorWord, VolumeName};

use super::home::{server, shown, volume};
use super::new_run::{done, finished, preparing, started};
use super::new_server::plan_step;
use super::*;

const NEW_BAR: &str = "Tab next field   Enter review   Esc cancel";
const SIZE_BAR: &str = "Tab next field   0-9 size in GB   Enter review   Esc cancel";
const KIND_BAR: &str = "Tab next field   Space/←/→ pick   Enter review   Esc cancel";
const ATTACH_BAR: &str = "Space/←/→ pick   Enter review   Esc cancel";
const GROW_BAR: &str = "0-9 size in GB   Enter review   Esc cancel";

/// orchard holding pgdata, harbor and willow holding none, data1 free; the settings say sgp.
fn harbor() -> Home {
    let word = |w: &str| VendorWord::try_from(w.to_owned()).unwrap();
    Home {
        servers: ["orchard", "harbor", "willow"]
            .map(|name| server(name, "machine ok", Vec::new()))
            .into(),
        volumes: vec![
            volume("data1", 40, Performance, None),
            volume("pgdata", 40, Performance, Some("orchard")),
        ],
        defaults: Some(Defaults {
            region: word("sgp"),
            size: word("vc2-1c-2gb"),
        }),
        ..Home::default()
    }
}

// The screen over `home` with the mark on data1, the first volume row.
fn on_data1(home: Home) -> Screen {
    let downs = home.servers.len();
    let mut screen = shown(home);
    for _ in 0..downs {
        screen.key(key(KeyCode::Down));
    }
    screen
}

fn new_form() -> Screen {
    let mut screen = on_data1(harbor());
    assert!(is_stay(screen.key(press('n'))));
    screen
}

fn tabbed(screen: &mut Screen, times: usize) {
    for _ in 0..times {
        screen.key(key(KeyCode::Tab));
    }
}

// The new form with data2, a size of 60 and standard, and Enter pressed.
fn asked_new() -> (Screen, Step) {
    let mut screen = new_form();
    type_text(&mut screen, "data2");
    tabbed(&mut screen, 1);
    screen.key(key(KeyCode::Backspace));
    screen.key(key(KeyCode::Backspace));
    type_text(&mut screen, "60");
    tabbed(&mut screen, 1);
    screen.key(press(' '));
    let step = screen.key(key(KeyCode::Enter));
    (screen, step)
}

fn name(name: &str) -> VolumeName {
    VolumeName::try_from(name.to_owned()).unwrap()
}

fn new_data2() -> VolumeAction {
    VolumeAction::New {
        name: name("data2"),
        size_gb: 60,
        kind: Standard,
    }
}

fn new_plan() -> Plan {
    Plan {
        title: "New volume data2 (60 GB, standard)".to_owned(),
        steps: vec![
            plan_step(
                Account::Vultr,
                Verb::Create,
                "volume: data2 (60 GB, standard)",
                Some("drydock storage destroy data2"),
            ),
            plan_step(Account::OnePassword, Verb::Record, "volume: data2", None),
        ],
    }
}

fn attach_form() -> Screen {
    let mut screen = on_data1(harbor());
    assert!(is_stay(screen.key(press('a'))));
    screen
}

// The grow form of data1, or of pgdata on orchard when `pgdata`.
fn grow_form(pgdata: bool) -> Screen {
    let mut screen = on_data1(harbor());
    if pgdata {
        screen.key(key(KeyCode::Down));
    }
    assert!(is_stay(screen.key(press('g'))));
    screen
}

fn grow_data1() -> Screen {
    grow_form(false)
}

fn destroy_data1() -> VolumeAction {
    VolumeAction::Destroy {
        name: name("data1"),
    }
}

fn destroy_plan() -> Plan {
    Plan {
        title: "Remove volume data1 (40 GB, performance)".to_owned(),
        steps: vec![
            plan_step(
                Account::Vultr,
                Verb::Remove,
                "volume: data1 (40 GB, performance)",
                None,
            ),
            plan_step(Account::OnePassword, Verb::Remove, "volume: data1", None),
        ],
    }
}

// D on data1, and the plan of its destroy shown.
fn destroy_review() -> Screen {
    let mut screen = on_data1(harbor());
    screen.key(press('D'));
    screen.on(Msg::ServerPlanned(Ok(destroy_plan())));
    screen
}

#[test]
fn n_on_a_volume_row_opens_the_new_volume_form_saying_the_region_it_is_made_in() {
    let rule = rule();
    let form = |below: &[&'static str]| {
        let mut top = vec![
            " drydock ─ new volume",
            &rule,
            "  Name      _",
            "  Size      40 GB",
            "  Kind      performance",
        ];
        top.extend(below);
        page(&top, NEW_BAR)
    };
    let table = [
        (
            "settings known",
            harbor(),
            form(&["", "  Made in region sgp, attached to nothing."]),
        ),
        (
            "no settings",
            Home {
                defaults: None,
                ..harbor()
            },
            form(&[]),
        ),
    ];
    for (case, home, shows) in table {
        let mut screen = on_data1(home);

        let step = screen.key(press('n'));

        assert!(is_stay(step), "{case}");
        assert_eq!(text(&screen), shows, "{case}");
    }
}

#[test]
fn the_size_takes_up_to_nine_digits_and_nothing_else() {
    let typed = |c: char| press(c);
    let new: fn() -> Screen = || {
        let mut screen = new_form();
        tabbed(&mut screen, 1);
        screen
    };
    let grow: fn() -> Screen = grow_data1;
    // (case, the form, the keys, its size row, its bar)
    let table = [
        ("in focus", new, vec![], "  Size      40_ GB", SIZE_BAR),
        (
            "a digit",
            new,
            vec![typed('5')],
            "  Size      405_ GB",
            SIZE_BAR,
        ),
        (
            "a backspace",
            new,
            vec![key(KeyCode::Backspace)],
            "  Size      4_ GB",
            SIZE_BAR,
        ),
        (
            "a letter",
            new,
            vec![typed('x')],
            "  Size      40_ GB",
            SIZE_BAR,
        ),
        (
            "a tenth digit",
            new,
            vec![typed('1'); 8],
            "  Size      401111111_ GB",
            SIZE_BAR,
        ),
        (
            "grow: a digit",
            grow,
            vec![typed('5')],
            "  New size  5_ GB",
            GROW_BAR,
        ),
        (
            "grow: a backspace",
            grow,
            vec![typed('5'), typed('6'), key(KeyCode::Backspace)],
            "  New size  5_ GB",
            GROW_BAR,
        ),
        (
            "grow: a letter",
            grow,
            vec![typed('x')],
            "  New size  _ GB",
            GROW_BAR,
        ),
        (
            "grow: a tenth digit",
            grow,
            vec![typed('1'); 10],
            "  New size  111111111_ GB",
            GROW_BAR,
        ),
    ];
    for (case, form, keys, size, bar) in table {
        let mut screen = form();

        for key in keys {
            screen.key(key);
        }

        let shown = rows(&screen, 80, 24);
        assert_eq!(shown[3], size, "{case}");
        assert_eq!(shown[23], format!("  {bar}"), "{case}");
    }
}

#[test]
fn a_name_typed_wider_than_its_column_shows_its_end() {
    let mut screen = new_form();
    let typed = format!("{}end", "a".repeat(50));

    type_text(&mut screen, &typed);

    let tail = format!("  Name      {}end_", "a".repeat(45));
    assert_eq!(rows(&screen, 80, 24)[2], tail);
}

#[test]
fn space_and_the_arrows_switch_the_kind_between_performance_and_standard() {
    let table = [
        (vec![], "performance"),
        (vec![press(' ')], "standard"),
        (vec![press(' '), press(' ')], "performance"),
        (vec![key(KeyCode::Right)], "standard"),
        (vec![key(KeyCode::Left), key(KeyCode::Left)], "performance"),
    ];
    for (keys, kind) in table {
        let mut screen = new_form();
        screen.key(key(KeyCode::BackTab));

        for key in &keys {
            screen.key(*key);
        }

        let shown = rows(&screen, 80, 24);
        assert_eq!(shown[4], format!("  Kind      {kind}"), "{keys:?}");
        assert_eq!(shown[23], format!("  {KIND_BAR}"), "{keys:?}");
    }
}

#[test]
fn enter_refuses_a_bad_name_or_size_and_puts_the_focus_on_it() {
    let refusal = |typed: &str| VolumeName::try_from(typed.to_owned()).unwrap_err();
    let table = [
        (
            "",
            "40",
            format!("  Name: {}", refusal("")),
            ["  Name      _", "  Size      40 GB"],
        ),
        (
            "Data!",
            "40",
            format!("  Name: {}", refusal("Data!")),
            ["  Name      Data!_", "  Size      40 GB"],
        ),
        (
            "data2",
            "",
            "  Size: a new volume is 10 GB or more".to_owned(),
            ["  Name      data2", "  Size      _ GB"],
        ),
        (
            "data2",
            "9",
            "  Size: a new volume is 10 GB or more".to_owned(),
            ["  Name      data2", "  Size      9_ GB"],
        ),
    ];
    for (name, size, error, fields) in table {
        let mut screen = new_form();
        type_text(&mut screen, name);
        tabbed(&mut screen, 1);
        screen.key(key(KeyCode::Backspace));
        screen.key(key(KeyCode::Backspace));
        type_text(&mut screen, size);
        tabbed(&mut screen, 1);

        let step = screen.key(key(KeyCode::Enter));

        assert!(is_stay(step), "{name} {size}");
        let shown = rows(&screen, 80, 24);
        assert_eq!(
            shown[2..8],
            [
                fields[0],
                fields[1],
                "  Kind      performance",
                "",
                "  Made in region sgp, attached to nothing.",
                "",
            ],
            "{name} {size}"
        );
        assert_eq!(shown[8], error, "{name} {size}");
    }
}

#[test]
fn any_key_after_a_refusal_clears_it() {
    let mut screen = new_form();
    screen.key(key(KeyCode::Enter));

    screen.key(key(KeyCode::Tab));

    assert!(!text(&screen).contains("Name:"), "{}", text(&screen));
}

#[test]
fn enter_on_a_filled_form_asks_for_the_plan_of_the_new_volume() {
    let (screen, step) = asked_new();

    assert!(
        matches!(&step, Step::PlanVolume(asked) if *asked == new_data2()),
        "{step:?}"
    );
    let shown = rows(&screen, 80, 24);
    assert!(
        shown[0].starts_with(" drydock ─ new volume \"data2\" ─ plan"),
        "{}",
        shown[0]
    );
    assert_eq!(
        shown[2],
        "  Reading 1Password and the accounts, read-only …"
    );
}

#[test]
fn a_plan_refused_goes_back_to_the_form_with_what_was_filled_in_and_why() {
    let why = "volume data2 already exists";
    let (mut screen, _) = asked_new();

    screen.on(Msg::ServerPlanned(Err(Error::failure(why))));

    let rule = rule();
    let error = format!("  The plan could not be made: {why}");
    assert_eq!(
        text(&screen),
        page(
            &[
                " drydock ─ new volume",
                &rule,
                "  Name      data2",
                "  Size      60 GB",
                "  Kind      standard",
                "",
                "  Made in region sgp, attached to nothing.",
                "",
                &error,
            ],
            KIND_BAR
        )
    );
}

#[test]
fn esc_on_a_form_goes_back_to_home_with_the_mark_where_it_was() {
    for form in [new_form, attach_form, grow_data1] {
        let mut screen = form();

        let step = screen.key(key(KeyCode::Esc));

        assert!(is_stay(step));
        assert_eq!(
            screen.selected(),
            Some(Selected::Volume(name("data1"))),
            "{}",
            text(&screen)
        );
    }
}

#[test]
fn a_on_a_free_volume_opens_the_attach_form_on_the_first_server_without_a_volume() {
    let screen = attach_form();

    let rule = rule();
    assert_eq!(
        text(&screen),
        page(
            &[
                " drydock ─ attach \"data1\"",
                &rule,
                "  Volume    data1 (40 GB, performance, sgp)",
                "  Server    harbor",
            ],
            ATTACH_BAR
        )
    );
}

#[test]
fn space_and_the_arrows_pick_round_the_servers_without_a_volume() {
    let table = [
        (vec![press(' ')], "willow"),
        (vec![key(KeyCode::Right)], "willow"),
        (vec![press(' '), press(' ')], "yarrow"),
        (vec![press(' '), press(' '), press(' ')], "harbor"),
        (vec![key(KeyCode::Left)], "yarrow"),
        (vec![key(KeyCode::Right), key(KeyCode::Left)], "harbor"),
    ];
    for (keys, picked) in table {
        // A third server without a volume, so that back and forward land apart.
        let mut home = harbor();
        (home.servers).push(server("yarrow", "machine ok", Vec::new()));
        let mut screen = on_data1(home);
        screen.key(press('a'));

        for key in &keys {
            screen.key(*key);
        }

        assert_eq!(
            rows(&screen, 80, 24)[3],
            format!("  Server    {picked}"),
            "{keys:?}"
        );
    }
}

#[test]
fn enter_on_the_attach_form_asks_for_the_plan_of_the_attach_shown() {
    let mut screen = attach_form();
    screen.key(press(' '));

    let step = screen.key(key(KeyCode::Enter));

    let attach = VolumeAction::Attach {
        name: name("data1"),
        server: ServerName::try_from("willow".to_owned()).unwrap(),
    };
    assert!(
        matches!(&step, Step::PlanVolume(asked) if *asked == attach),
        "{step:?}"
    );
    let header = &rows(&screen, 80, 24)[0];
    assert!(
        header.starts_with(" drydock ─ attach \"data1\" to \"willow\" ─ plan"),
        "{header}"
    );
}

#[test]
fn an_attach_plan_refused_goes_back_to_the_attach_form_on_the_server_picked_and_why() {
    let why = "volume data1 is in sgp and harbor in ewr: a volume attaches only to a server of its own region";
    let mut screen = attach_form();
    screen.key(key(KeyCode::Enter));

    screen.on(Msg::ServerPlanned(Err(Error::failure(why))));

    let rule = rule();
    assert_eq!(
        text(&screen),
        page(
            &[
                " drydock ─ attach \"data1\"",
                &rule,
                "  Volume    data1 (40 GB, performance, sgp)",
                "  Server    harbor",
                "",
                "  The plan could not be made: volume data1 is in sgp and harbor in ewr: a",
                "  volume attaches only to a server of its own region",
            ],
            ATTACH_BAR
        )
    );
}

#[test]
fn the_plan_of_a_new_volume_is_shown_and_y_runs_that_plan() {
    let (mut screen, _) = asked_new();
    screen.on(Msg::ServerPlanned(Ok(new_plan())));
    let shown = text(&screen);

    let step = screen.key(press('y'));

    let rule = rule();
    assert_eq!(
        shown,
        page(
            &[
                " drydock ─ new volume \"data2\" ─ plan                                    2 steps",
                &rule,
                "  New volume data2 (60 GB, standard)",
                "",
                "  1.  Vultr      create   volume: data2 (60 GB, standard)",
                "  2.  1Password  record   volume: data2",
                "",
                "  Undo: drydock storage destroy data2",
                "",
                "  Writes to 1Password: 1",
            ],
            "y do it   n cancel   ? help"
        )
    );
    assert!(
        matches!(&step, Step::RunVolume(asked, plan) if *asked == new_data2() && *plan == new_plan()),
        "{step:?}"
    );
    let header = &rows(&screen, 80, 24)[0];
    assert!(
        header.starts_with(" drydock ─ new volume \"data2\" ─ running"),
        "{header}"
    );
}

#[test]
fn a_volume_run_that_ends_goes_back_to_cloud_with_the_volume_read_again() {
    let (mut screen, _) = asked_new();
    screen.on(Msg::ServerPlanned(Ok(new_plan())));
    screen.key(press('y'));
    for event in [
        preparing(),
        started(0),
        done(0),
        started(1),
        done(1),
        finished(Ending::Done),
    ] {
        screen.on(event);
    }
    let mut read_again = harbor();
    (read_again.volumes).push(volume("data2", 60, Standard, None));
    screen.on(Msg::Ran(Ok(read_again)));
    let bar = rows(&screen, 80, 24)[23].clone();

    let step = screen.key(key(KeyCode::Enter));

    assert_eq!(
        bar,
        "  Enter or q back to Cloud   d details   l output   ? help"
    );
    assert!(is_stay(step));
    let home = text(&screen);
    assert!(home.starts_with(" drydock    [Cloud]"), "{home}");
    assert!(home.contains("\n  data2 "), "{home}");
}

#[test]
fn n_on_the_plan_of_a_new_volume_goes_back_to_home_with_the_mark_where_it_was() {
    let (mut screen, _) = asked_new();
    screen.on(Msg::ServerPlanned(Ok(new_plan())));

    let step = screen.key(press('n'));

    assert!(is_stay(step));
    assert_eq!(
        screen.selected(),
        Some(Selected::Volume(name("data1"))),
        "{}",
        text(&screen)
    );
}

#[test]
fn the_server_row_of_an_attach_plan_is_placed_on_the_server_with_its_footnote() {
    let mut screen = attach_form();
    screen.key(key(KeyCode::Enter));
    let harbor = ServerName::try_from("harbor".to_owned()).unwrap();

    screen.on(Msg::ServerPlanned(Ok(Plan {
        title: "Attach volume data1 to harbor".to_owned(),
        steps: vec![
            plan_step(
                Account::Vultr,
                Verb::Change,
                "volume: data1 (attach to harbor)",
                None,
            ),
            plan_step(Account::OnePassword, Verb::Record, "volume: data1", None),
            PlanStep::mount(&name("data1")).on(&harbor),
        ],
    })));

    let rule = rule();
    assert_eq!(
        text(&screen),
        page(
            &[
                " drydock ─ attach \"data1\" to \"harbor\" ─ plan                            3 steps",
                &rule,
                "  Attach volume data1 to harbor",
                "",
                "  1.  Vultr      change   volume: data1 (attach to harbor)",
                "  2.  1Password  record   volume: data1",
                "  3.  harbor     mount    volume: data1  *",
                "",
                "  * step 3: formats it first when it shows no data at all",
                "",
                "  Writes to 1Password: 1",
            ],
            "y do it   n cancel   ? help"
        )
    );
}

#[test]
fn a_volume_run_prepares_before_its_first_step_even_one_a_killed_run_left() {
    let mut plan = new_plan();
    (plan.steps).insert(0, PlanStep::volume_left_behind(&name("data2"), false));
    let table = [
        ("the yes", vec![], "…"),
        ("preparing", vec![preparing()], "…"),
        ("the first step started", vec![preparing(), started(0)], "✓"),
    ];
    for (case, events, mark) in table {
        let (mut screen, _) = asked_new();
        screen.on(Msg::ServerPlanned(Ok(plan.clone())));
        screen.key(press('y'));

        for event in events {
            screen.on(event);
        }

        let shown = rows(&screen, 80, 24);
        assert_eq!(shown[2], format!("  {mark} prepare"), "{case}");
        assert!(
            shown[3].contains("1Password  record   volume: data2 (left"),
            "{case}: {}",
            shown[3]
        );
    }
}

#[test]
fn ctrl_c_before_a_volume_run_prepares_asks_whether_to_stop_before_the_first_step() {
    // A plan that leads with a row a killed run left still prepares first when it is a volume's.
    let mut plan = new_plan();
    (plan.steps).insert(0, PlanStep::volume_left_behind(&name("data2"), false));
    let (mut screen, _) = asked_new();
    screen.on(Msg::ServerPlanned(Ok(plan)));
    screen.key(press('y'));

    screen.key(ctrl('c'));

    assert_eq!(
        rows(&screen, 80, 24)[23],
        "  Stop before the first step?   y stop   n or Esc go on"
    );
}

#[test]
fn g_opens_the_grow_form_saying_where_the_volume_is_and_takes_the_new_size() {
    let table = [(false, "data1", "free"), (true, "pgdata", "on orchard")];
    for (pgdata, volume, place) in table {
        let mut screen = grow_form(pgdata);
        let shown = text(&screen);

        type_text(&mut screen, "80");

        let rule = rule();
        let header = format!(" drydock ─ grow \"{volume}\"");
        let described = format!("  Volume    {volume} (40 GB, performance, {place})");
        assert_eq!(
            shown,
            page(&[&header, &rule, &described, "  New size  _ GB"], GROW_BAR)
        );
        assert_eq!(rows(&screen, 80, 24)[3], "  New size  80_ GB", "{volume}");
    }
}

#[test]
fn the_volume_row_of_a_form_shows_the_start_of_a_description_too_long_for_its_column() {
    let mut home = harbor();
    (home.servers).push(server("orchard-production-1", "machine ok", Vec::new()));
    (home.volumes).push(volume(
        "postgres-data-archive-2026",
        40,
        Performance,
        Some("orchard-production-1"),
    ));
    let mut screen = on_data1(home);
    screen.key(key(KeyCode::Down));
    screen.key(key(KeyCode::Down));

    screen.key(press('g'));

    assert_eq!(
        rows(&screen, 80, 24)[2],
        "  Volume    postgres-data-archive-2026 (40 GB, performance, …"
    );
}

#[test]
fn enter_refuses_a_new_size_that_is_not_a_whole_number_of_gb() {
    for typed in ["", "0"] {
        let mut screen = grow_data1();
        type_text(&mut screen, typed);

        let step = screen.key(key(KeyCode::Enter));

        assert!(is_stay(step), "{typed:?}");
        let shown = rows(&screen, 80, 24);
        assert_eq!(
            shown[4..6],
            ["".to_owned(), "  New size: a whole number of GB".to_owned()],
            "{typed:?}"
        );
    }
}

#[test]
fn enter_on_the_grow_form_asks_for_the_plan_of_the_new_size() {
    let mut screen = grow_form(true);
    type_text(&mut screen, "80");

    let step = screen.key(key(KeyCode::Enter));

    let grow = VolumeAction::Grow {
        name: name("pgdata"),
        size_gb: 80,
    };
    assert!(
        matches!(&step, Step::PlanVolume(asked) if *asked == grow),
        "{step:?}"
    );
    let header = &rows(&screen, 80, 24)[0];
    assert!(
        header.starts_with(" drydock ─ grow \"pgdata\" to 80 GB ─ plan"),
        "{header}"
    );
}

#[test]
fn a_grow_plan_refused_goes_back_to_the_grow_form_with_the_size_typed_and_why() {
    let why = "volume pgdata is 40 GB: a grow takes it to more";
    let mut screen = grow_form(true);
    type_text(&mut screen, "30");
    screen.key(key(KeyCode::Enter));

    screen.on(Msg::ServerPlanned(Err(Error::failure(why))));

    let rule = rule();
    let error = format!("  The plan could not be made: {why}");
    assert_eq!(
        text(&screen),
        page(
            &[
                " drydock ─ grow \"pgdata\"",
                &rule,
                "  Volume    pgdata (40 GB, performance, on orchard)",
                "  New size  30_ GB",
                "",
                &error,
            ],
            GROW_BAR
        )
    );
}

#[test]
fn the_destroy_of_a_free_volume_says_its_data_goes_and_asks_for_its_name() {
    let mut screen = on_data1(harbor());

    let step = screen.key(press('D'));
    screen.on(Msg::ServerPlanned(Ok(destroy_plan())));

    assert!(
        matches!(&step, Step::PlanVolume(asked) if *asked == destroy_data1()),
        "{step:?}"
    );
    let rule = rule();
    assert_eq!(
        text(&screen),
        page(
            &[
                " drydock ─ destroy volume \"data1\" ─ plan                                2 steps",
                &rule,
                "  Remove volume data1 (40 GB, performance)",
                "",
                "  1.  Vultr      remove   volume: data1 (40 GB, performance)",
                "  2.  1Password  remove   volume: data1",
                "",
                "  Deleted: volume data1 (40 GB, performance) and all data on it. This cannot",
                "  be undone.",
                "",
                "  Writes to 1Password: 0",
                "  Deletes from 1Password: 1",
            ],
            "Type data1 to delete the volume and all data on it: _   Esc cancel"
        )
    );
}

#[test]
fn each_letter_is_typed_into_the_volume_name_and_a_wrong_name_is_asked_again() {
    let table = [
        (
            "y",
            "  Type data1 to delete the volume and all data on it: y_   Esc cancel",
        ),
        (
            "P",
            "  Type data1 to delete the volume and all data on it: P_   Esc cancel",
        ),
        (
            "wrong\n",
            "  That is not the name; type it again: _   Esc cancel",
        ),
    ];
    for (typed, bar) in table {
        let mut screen = destroy_review();

        for letter in typed.chars() {
            let event = match letter {
                '\n' => key(KeyCode::Enter),
                _ => press(letter),
            };
            assert!(is_stay(screen.key(event)), "{typed:?}");
        }

        assert_eq!(rows(&screen, 80, 24)[23], bar, "{typed:?}");
    }
}

#[test]
fn the_volume_name_typed_runs_the_destroy_of_the_plan_shown() {
    let mut screen = destroy_review();
    type_text(&mut screen, "data1");

    let step = screen.key(key(KeyCode::Enter));

    assert!(
        matches!(&step, Step::RunVolume(asked, plan) if *asked == destroy_data1() && *plan == destroy_plan()),
        "{step:?}"
    );
}

#[test]
fn esc_on_a_volume_destroy_goes_back_to_home_with_the_mark_on_the_volume() {
    let mut screen = destroy_review();

    let step = screen.key(key(KeyCode::Esc));

    assert!(is_stay(step));
    assert_eq!(screen.selected(), Some(Selected::Volume(name("data1"))));
}

#[test]
fn help_on_a_volume_destroy_says_the_volume_s_name_does_the_plan() {
    let mut screen = destroy_review();

    screen.key(press('?'));

    let shown = text(&screen);
    assert!(
        shown.contains("  Enter        do the plan: the volume's name\n"),
        "{shown}"
    );
}

#[test]
fn a_volume_name_of_the_longest_length_typed_with_one_letter_more_is_refused() {
    let longest = "abcdefghijklmnopqrstuvwxyz012345";
    let mut home = harbor();
    (home.volumes).push(volume(longest, 40, Performance, None));
    let mut screen = on_data1(home);
    screen.key(key(KeyCode::Down));
    screen.key(key(KeyCode::Down));
    screen.key(press('D'));
    screen.on(Msg::ServerPlanned(Ok(destroy_plan())));
    type_text(&mut screen, &format!("{longest}x"));

    let step = screen.key(key(KeyCode::Enter));

    assert!(is_stay(step));
    assert_eq!(
        rows(&screen, 80, 24)[23],
        "  That is not the name; type it again: _   Esc cancel"
    );
}

#[test]
fn a_volume_destroy_with_no_plan_goes_back_to_home_saying_why() {
    let mut screen = on_data1(harbor());
    screen.key(press('D'));
    screen.on(Msg::ServerPlanned(Err(Error::failure(
        "1Password is not answering",
    ))));
    let shown = text(&screen);
    assert!(shown.contains("> data1"), "{shown}");
    assert!(
        shown.contains("  The plan could not be made: 1Password is not answering"),
        "{shown}"
    );
}
