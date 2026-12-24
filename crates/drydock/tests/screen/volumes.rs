//! A volume's forms from its row on Home, and what the tests of each action share: the Home they
//! start from and the forms they open. The actions' own tests are in `volume_new`,
//! `volume_attach`, `volume_grow` and `volume_destroy`.

use crossterm::event::KeyCode;
use drydock::model::Defaults;
use drydock::screen::{Home, Screen, Selected};
use drydock_core::types::VolumeKind::Performance;
use drydock_core::types::{VendorWord, VolumeName};

use super::home::{server, shown, volume};
use super::*;

pub(super) const SIZE_BAR: &str = "Tab next field   0-9 size in GB   Enter review   Esc cancel";
pub(super) const GROW_BAR: &str = "0-9 size in GB   Enter review   Esc cancel";

/// orchard holding pgdata, harbor and willow holding none, data1 free; the settings say sgp.
pub(super) fn harbor() -> Home {
    let word = |w: &str| VendorWord::try_from(w.to_owned()).unwrap();
    Home {
        servers: ["orchard", "harbor", "willow"]
            .map(|name| server(name, Vec::new()))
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
pub(super) fn on_data1(home: Home) -> Screen {
    let downs = home.servers.len();
    let mut screen = shown(home);
    for _ in 0..downs {
        screen.key(key(KeyCode::Down));
    }
    screen
}

pub(super) fn name(name: &str) -> VolumeName {
    VolumeName::try_from(name.to_owned()).unwrap()
}

pub(super) fn new_form() -> Screen {
    let mut screen = on_data1(harbor());
    assert!(is_stay(screen.key(press('n'))));
    screen
}

pub(super) fn tabbed(screen: &mut Screen, times: usize) {
    for _ in 0..times {
        screen.key(key(KeyCode::Tab));
    }
}

pub(super) fn attach_form() -> Screen {
    let mut screen = on_data1(harbor());
    assert!(is_stay(screen.key(press('a'))));
    screen
}

// The grow form of data1, or of pgdata on orchard when `pgdata`.
pub(super) fn grow_form(pgdata: bool) -> Screen {
    let mut screen = on_data1(harbor());
    if pgdata {
        screen.key(key(KeyCode::Down));
    }
    assert!(is_stay(screen.key(press('g'))));
    screen
}

pub(super) fn grow_data1() -> Screen {
    grow_form(false)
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
