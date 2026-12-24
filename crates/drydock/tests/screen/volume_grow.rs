//! A grow of a volume from its row on Home: the form and the plan that follows it.

use crossterm::event::KeyCode;
use drydock::engine::VolumeAction;
use drydock::screen::{Msg, Step};
use drydock_core::error::Error;
use drydock_core::types::VolumeKind::Performance;

use super::home::{server, volume};
use super::volumes::{GROW_BAR, grow_data1, grow_form, harbor, name, on_data1};
use super::*;

#[test]
fn g_opens_the_grow_form_saying_where_the_volume_is_and_takes_the_new_size() {
    let table = [(false, "data1", "free"), (true, "pgdata", "on orchard")];
    for (pgdata, volume, place) in table {
        let mut screen = grow_form(pgdata);
        let shown = text(&screen);

        type_text(&mut screen, "80");

        let rule = rule();
        let header = header(" drydock ─ grow volume", volume);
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
    (home.servers).push(server("orchard-production-1", Vec::new()));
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
        header.starts_with(" drydock ─ grow volume ─ plan"),
        "{header}"
    );
}

#[test]
fn a_grow_plan_refused_goes_back_to_the_grow_form_with_the_size_typed_and_why() {
    let why = "volume pgdata is 40 GB: a grow takes it to more";
    let mut screen = grow_form(true);
    type_text(&mut screen, "30");
    screen.key(key(KeyCode::Enter));

    screen.on(Msg::Planned(Err(Error::failure(why))));

    let rule = rule();
    let error = format!("  The plan could not be made: {why}");
    assert_eq!(
        text(&screen),
        page(
            &[
                &header(" drydock ─ grow volume", "pgdata"),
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
