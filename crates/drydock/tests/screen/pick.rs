//! The new-server form's pick lists: opened with Space in Region or Size, read from Vultr by the
//! caller, shown, chosen from or left.

use drydock::screen::{Msg, Screen, Step, Wanted};
use drydock::vendor::Listed;
use drydock_core::error::Error;

use super::new_server::{
    HINT, action, asked, form_page, orchard_plan, planned, prefilled_form, unlocked,
};
use super::*;

const READING_BAR: &str = "Esc back to the form   Ctrl-c quit";
const VULTR_REFUSED: &str = "Vultr refused the call or did not answer: check the API key and that this Mac's address is allowed in Vultr";
const SHOWN_BAR: &str = "Up/Down move   Enter pick   Esc back to the form   Ctrl-c quit";

fn listed(rows: &[(&str, &str)]) -> Vec<Listed> {
    rows.iter()
        .map(|(id, note)| Listed {
            id: (*id).to_owned(),
            note: (*note).to_owned(),
            group: None,
            warning: None,
        })
        .collect()
}

fn regions() -> Vec<Listed> {
    listed(&[("ewr", "New Jersey, US"), ("sgp", "Singapore, SG")])
}

fn sizes() -> Vec<Listed> {
    listed(&[
        ("vc2-1c-512mb", "1 CPU, 512 MB, 10 GB disk, $2.50/month"),
        ("vc2-1c-2gb", "1 CPU, 2 GB, 55 GB disk, $10/month"),
    ])
}

fn sizes_of(region: &str) -> Wanted {
    Wanted::Sizes {
        region: region.to_owned(),
    }
}

fn reading(kind: &str, what: &str) -> String {
    let rule = rule();
    page(
        &[
            &format!(" drydock ─ new server ─ {kind}"),
            &rule,
            &format!("  Reading Vultr's {what}, read-only …"),
            "",
            "  Nothing of your servers or accounts is changed.",
        ],
        READING_BAR,
    )
}

// A row of a list: the arrow or two spaces, the id in 16 columns, the note, the tag.
fn row(arrow: bool, id: &str, note: &str, tag: &str) -> String {
    format!("{}{id:<16}{note}{tag}", if arrow { "> " } else { "  " })
}

fn shown(kind: &str, title: &str, rows: &[String]) -> String {
    let rule = rule();
    let header = format!(" drydock ─ new server ─ {kind}");
    let title = format!("  Vultr's {title}");
    let mut top = vec![header.as_str(), rule.as_str(), title.as_str(), ""];
    top.extend(rows.iter().map(String::as_str));
    page(&top, SHOWN_BAR)
}

// The prefilled form with the cursor in Region, whose text is `text` afterwards.
fn region_form(text: &str) -> Screen {
    let mut screen = prefilled_form();
    screen.key(key(KeyCode::Tab));
    for _ in 0..20 {
        screen.key(key(KeyCode::Backspace));
    }
    type_text(&mut screen, text);
    screen
}

#[test]
fn a_region_and_a_size_picked_from_the_lists_go_on_as_picked() {
    let mut screen = prefilled_form();
    type_text(&mut screen, "orchard");
    screen.key(key(KeyCode::Tab));
    screen.key(press(' '));
    screen.on(Msg::Listed(
        Wanted::Regions { network: None },
        Ok(regions()),
    ));
    screen.key(key(KeyCode::Up));
    screen.key(key(KeyCode::Enter));
    screen.key(key(KeyCode::Tab));
    screen.key(press(' '));
    screen.on(Msg::Listed(sizes_of("ewr"), Ok(sizes())));
    screen.key(key(KeyCode::Up));
    screen.key(key(KeyCode::Enter));

    let step = screen.key(key(KeyCode::Enter));

    assert!(
        matches!(&step, Step::PlanServer(asked) if *asked == action("orchard", Some("ewr"), Some("vc2-1c-512mb"))),
        "{step:?}"
    );
}

#[test]
fn the_list_key_in_region_asks_for_the_regions_and_the_page_waits_for_them() {
    let mut screen = region_form("sgp");

    let step = screen.key(press(' '));

    assert!(
        matches!(step, Step::List(Wanted::Regions { network: None })),
        "{step:?}"
    );
    assert_eq!(text(&screen), reading("region", "regions"));
}

#[test]
fn the_list_key_in_size_asks_for_the_sizes_of_the_regions_text_else_the_default_region() {
    let to_size = |mut screen: Screen| {
        screen.key(key(KeyCode::Tab));
        screen
    };
    let table = [
        ("the region typed", to_size(region_form("ewr")), "ewr"),
        ("the default region", to_size(region_form("")), "sgp"),
    ];
    for (case, mut screen, region) in table {
        let step = screen.key(press(' '));

        assert!(
            matches!(&step, Step::List(asked) if *asked == sizes_of(region)),
            "{case}: {step:?}"
        );
        assert_eq!(
            text(&screen),
            reading("size", &format!("sizes in region {region}")),
            "{case}"
        );
    }
}

#[test]
fn the_list_key_in_size_without_any_region_reads_nothing_and_says_to_give_one() {
    let mut screen = unlocked();
    screen.key(press('n'));
    screen.key(key(KeyCode::Tab));
    screen.key(key(KeyCode::Tab));

    let step = screen.key(press(' '));

    assert!(is_stay(step));
    assert_eq!(
        text(&screen),
        form_page(
            HINT,
            HINT,
            "_",
            &["", "  Give a region first: the sizes depend on it"]
        )
    );
}

#[test]
fn the_list_key_does_nothing_on_any_other_page() {
    let table = [
        ("Home", unlocked()),
        ("the planning page", asked()),
        ("the plan page", planned(orchard_plan())),
    ];
    for (case, mut screen) in table {
        let before = text(&screen);

        let step = screen.key(press(' '));

        assert!(is_stay(step), "{case}");
        assert_eq!(text(&screen), before, "{case}");
    }
}

#[test]
fn the_list_starts_on_the_row_of_the_fields_text_and_tags_that_row_and_the_default() {
    // The Region text, and the three rows as drawn with the arrow where it must start.
    let table = [
        (
            "the default",
            "sgp",
            [
                row(false, "ewr", "New Jersey, US", ""),
                row(true, "sgp", "Singapore, SG", "  (now, default)"),
            ],
        ),
        (
            "another region",
            "ewr",
            [
                row(true, "ewr", "New Jersey, US", "  (now)"),
                row(false, "sgp", "Singapore, SG", "  (default)"),
            ],
        ),
        (
            "a text not in the list",
            "abc",
            [
                row(true, "ewr", "New Jersey, US", ""),
                row(false, "sgp", "Singapore, SG", "  (default)"),
            ],
        ),
    ];
    for (case, typed, rows) in table {
        let mut screen = region_form(typed);
        screen.key(press(' '));

        screen.on(Msg::Listed(
            Wanted::Regions { network: None },
            Ok(regions()),
        ));

        assert_eq!(text(&screen), shown("region", "regions", &rows), "{case}");
    }
}

#[test]
fn the_sizes_list_names_its_region_and_its_rows_carry_the_disk_and_the_price() {
    let mut screen = region_form("sgp");
    screen.key(key(KeyCode::Tab));
    screen.key(press(' '));

    screen.on(Msg::Listed(sizes_of("sgp"), Ok(sizes())));

    assert_eq!(
        text(&screen),
        shown(
            "size",
            "sizes in region sgp",
            &[
                row(
                    false,
                    "vc2-1c-512mb",
                    "1 CPU, 512 MB, 10 GB disk, $2.50/month",
                    ""
                ),
                row(
                    true,
                    "vc2-1c-2gb",
                    "1 CPU, 2 GB, 55 GB disk, $10/month",
                    "  (now, default)"
                ),
            ]
        )
    );
}

// Sizes of two groups, as `vultr_sizes` answers them: no High frequency, no Dedicated CPU.
fn kinds() -> Vec<Listed> {
    [
        (
            "Regular",
            "vc2-1c-512mb",
            "1 CPU, 512 MB, 10 GB disk, $2.50/month",
        ),
        (
            "Regular",
            "vc2-1c-2gb",
            "1 CPU, 2 GB, 55 GB disk, $10/month",
        ),
        (
            "High performance",
            "vhp-1c-1gb-amd",
            "1 CPU, 1 GB, 25 GB disk, $6/month",
        ),
        (
            "High performance",
            "vhp-2c-2gb-amd",
            "2 CPU, 2 GB, 50 GB disk, $12/month",
        ),
    ]
    .map(|(group, id, note)| Listed {
        id: id.to_owned(),
        note: note.to_owned(),
        group: Some(group),
        warning: None,
    })
    .to_vec()
}

// The size list of `kinds()` opened from Size, whose text is `size` before it.
fn kinds_opened(size: &str) -> Screen {
    let mut screen = region_form("sgp");
    screen.key(key(KeyCode::Tab));
    for _ in 0..20 {
        screen.key(key(KeyCode::Backspace));
    }
    type_text(&mut screen, size);
    screen.key(press(' '));
    screen.on(Msg::Listed(sizes_of("sgp"), Ok(kinds())));
    screen
}

fn heading(name: &str) -> String {
    format!("  ── {name} ──")
}

#[test]
fn the_sizes_list_puts_each_groups_name_on_a_row_of_its_own_that_the_cursor_skips() {
    let mut screen = kinds_opened("vc2-1c-2gb");
    let rows_of = |at: usize| {
        vec![
            heading("Regular"),
            row(
                at == 0,
                "vc2-1c-512mb",
                "1 CPU, 512 MB, 10 GB disk, $2.50/month",
                "",
            ),
            row(
                at == 1,
                "vc2-1c-2gb",
                "1 CPU, 2 GB, 55 GB disk, $10/month",
                "  (now, default)",
            ),
            heading("High performance"),
            row(
                at == 2,
                "vhp-1c-1gb-amd",
                "1 CPU, 1 GB, 25 GB disk, $6/month",
                "",
            ),
            row(
                at == 3,
                "vhp-2c-2gb-amd",
                "2 CPU, 2 GB, 50 GB disk, $12/month",
                "",
            ),
        ]
    };

    assert_eq!(
        text(&screen),
        shown("size", "sizes in region sgp", &rows_of(1))
    );
    screen.key(key(KeyCode::Down));
    assert_eq!(
        text(&screen),
        shown("size", "sizes in region sgp", &rows_of(2))
    );
    screen.key(key(KeyCode::Up));
    assert_eq!(
        text(&screen),
        shown("size", "sizes in region sgp", &rows_of(1))
    );
}

#[test]
fn the_sizes_list_starts_on_the_current_size_in_whichever_group_it_is() {
    let screen = kinds_opened("vhp-2c-2gb-amd");

    let shown = rows(&screen, 80, 24);

    assert_eq!(shown[7], heading("High performance"));
    assert_eq!(
        shown[9],
        row(
            true,
            "vhp-2c-2gb-amd",
            "2 CPU, 2 GB, 50 GB disk, $12/month",
            "  (now)"
        )
    );
}

#[test]
fn an_id_longer_than_the_column_widens_the_column_of_its_group_only() {
    let sized = [
        (
            "Regular",
            "vc2-1c-2gb",
            "1 CPU, 2 GB, 55 GB disk, $10/month",
        ),
        (
            "Dedicated CPU",
            "voc-g-16c-64gb-300s-intel",
            "16 CPU, 64 GB, 300 GB disk, $400/month",
        ),
    ]
    .map(|(group, id, note)| Listed {
        id: id.to_owned(),
        note: note.to_owned(),
        group: Some(group),
        warning: None,
    });
    let mut screen = region_form("sgp");
    screen.key(key(KeyCode::Tab));
    screen.key(press(' '));

    screen.on(Msg::Listed(sizes_of("sgp"), Ok(sized.to_vec())));

    // The 25-character id makes its own group's column 27 wide; the Regular row keeps its width.
    assert_eq!(
        text(&screen),
        shown(
            "size",
            "sizes in region sgp",
            &[
                heading("Regular"),
                row(
                    true,
                    "vc2-1c-2gb",
                    "1 CPU, 2 GB, 55 GB disk, $10/month",
                    "  (now, default)"
                ),
                heading("Dedicated CPU"),
                format!(
                    "  {:<27}16 CPU, 64 GB, 300 GB disk, $400/month",
                    "voc-g-16c-64gb-300s-intel"
                ),
            ]
        )
    );
}

#[test]
fn a_long_sizes_list_scrolls_with_its_headings_among_the_rows_and_stops_at_both_ends() {
    // 80 sizes in the four groups, 20 each, and the 4 headings: 84 rows.
    let groups = [
        "Regular",
        "High frequency",
        "High performance",
        "Dedicated CPU",
    ];
    let many: Vec<Listed> = (0..80)
        .map(|i| Listed {
            id: format!("s{i:02}"),
            note: "note".to_owned(),
            group: Some(groups[i / 20]),
            warning: None,
        })
        .collect();
    let mut screen = region_form("sgp");
    screen.key(key(KeyCode::Tab));
    screen.key(press(' '));
    screen.on(Msg::Listed(sizes_of("sgp"), Ok(many)));

    for _ in 0..200 {
        screen.key(key(KeyCode::Up));
    }
    let top = rows(&screen, 80, 24);
    for _ in 0..200 {
        screen.key(key(KeyCode::Down));
    }
    let bottom = rows(&screen, 80, 24);

    assert_eq!(top[4], heading("Regular"));
    assert_eq!(top[5], row(true, "s00", "note", ""));
    assert_eq!(top[21], "  … 67 more rows");
    // The window starts inside the last group: its heading takes the first line.
    assert_eq!(bottom[4], heading("Dedicated CPU"));
    assert_eq!(bottom[5], row(false, "s64", "note", ""));
    assert_eq!(bottom[20], row(true, "s79", "note", ""));
    assert_eq!(bottom[21], "  … 67 more rows (67 above, 0 below)");
}

#[test]
fn a_failed_read_goes_back_to_the_form_with_the_cause_and_typing_works() {
    let mut screen = region_form("sgp");
    screen.key(press(' '));

    screen.on(Msg::Listed(
        Wanted::Regions { network: None },
        Err(Error::failure(VULTR_REFUSED)),
    ));

    // One sentence, wrapped as the form wraps any error.
    assert_eq!(
        text(&screen),
        form_page(
            HINT,
            "sgp_",
            "vc2-1c-2gb",
            &[
                "",
                "  Vultr refused the call or did not answer: check the API key and that this",
                "  Mac's address is allowed in Vultr"
            ]
        )
    );
    assert!(is_stay(screen.key(press('x'))));
    assert_eq!(text(&screen), form_page(HINT, "sgpx_", "vc2-1c-2gb", &[]));
}

#[test]
fn a_read_that_lists_nothing_goes_back_to_the_form_and_says_so() {
    let table = [
        (Wanted::Regions { network: None }, "Vultr lists no region"),
        (sizes_of("sgp"), "Vultr lists no size in region sgp"),
    ];
    for (wanted, message) in table {
        let mut screen = region_form("sgp");
        if wanted != (Wanted::Regions { network: None }) {
            screen.key(key(KeyCode::Tab));
        }
        screen.key(press(' '));

        screen.on(Msg::Listed(wanted.clone(), Ok(Vec::new())));

        let shown = rows(&screen, 80, 24);
        assert_eq!(shown[7], "", "{wanted:?}");
        assert_eq!(shown[8], format!("  {message}"), "{wanted:?}");
    }
}

// The regions list of `n` rows `r00`, `r01` … shown, with the cursor on the first.
fn opened_with(n: usize) -> Screen {
    let many: Vec<Listed> = (0..n)
        .map(|i| Listed {
            id: format!("r{i:02}"),
            note: "note".to_owned(),
            group: None,
            warning: None,
        })
        .collect();
    let mut screen = region_form("r00");
    screen.key(press(' '));
    screen.on(Msg::Listed(Wanted::Regions { network: None }, Ok(many)));
    screen
}

#[test]
fn a_list_of_18_rows_fits_the_page_and_the_19th_row_makes_it_show_17_and_the_count() {
    let full = rows(&opened_with(18), 80, 24);
    let over = rows(&opened_with(19), 80, 24);

    assert_eq!(full[21], row(false, "r17", "note", ""));
    assert_eq!(over[20], row(false, "r16", "note", ""));
    assert_eq!(over[21], "  … 2 more rows");
}

#[test]
fn a_list_longer_than_the_page_shows_17_rows_and_says_how_many_are_out_of_sight() {
    let mut screen = opened_with(30);
    let at = |screen: &Screen| rows(screen, 80, 24);

    let top = at(&screen);

    assert_eq!(top[4], row(true, "r00", "note", "  (now)"));
    for _ in 0..20 {
        assert!(is_stay(screen.key(key(KeyCode::Down))));
    }
    let scrolled = at(&screen);
    assert_eq!(scrolled[4], row(false, "r04", "note", ""));
    assert_eq!(scrolled[20], row(true, "r20", "note", ""));
    assert_eq!(scrolled[21], "  … 13 more rows (4 above, 9 below)");
    // One Up moves the cursor one row, and the window starts 16 rows above it.
    assert!(is_stay(screen.key(key(KeyCode::Up))));
    assert_eq!(at(&screen)[20], row(true, "r19", "note", ""));
}

#[test]
fn the_sizes_list_uses_the_terminals_width_and_at_80_columns_cuts_a_notes_end_not_its_tag() {
    let id = "voc-g-16c-64gb-300s-intel";
    let note = "16 CPU, 64 GB, 300 GB disk, $400/month, 10 Gbps, AMD EPYC";
    let sized = [
        (
            "Regular",
            "vc2-1c-2gb",
            "1 CPU, 2 GB, 55 GB disk, $10/month",
        ),
        ("Dedicated CPU", id, note),
    ]
    .map(|(group, id, note)| Listed {
        id: id.to_owned(),
        note: note.to_owned(),
        group: Some(group),
        warning: None,
    });
    let opened = |width: u16| {
        let mut screen = region_form("sgp");
        screen.key(key(KeyCode::Tab));
        for _ in 0..20 {
            screen.key(key(KeyCode::Backspace));
        }
        type_text(&mut screen, id);
        screen.key(press(' '));
        screen.on(Msg::Listed(sizes_of("sgp"), Ok(sized.to_vec())));
        rows(&screen, width, 24)
    };

    let (narrow, wide) = (opened(80), opened(120));

    // At 80 columns a row is 78 wide: 49 after the 29 of arrow and id column (27 wide for this
    // group), and 42 for the note once the tag has its 7.
    let default_row = row(
        false,
        "vc2-1c-2gb",
        "1 CPU, 2 GB, 55 GB disk, $10/month",
        "  (default)",
    );
    let cut: String = note.chars().take(41).collect();
    assert_eq!(narrow[1], "─".repeat(80));
    assert_eq!(narrow[5], default_row);
    assert_eq!(narrow[7], format!("> {id:<27}{cut}…  (now)"));
    assert_eq!(narrow[22], "─".repeat(80));
    assert_eq!(wide[1], "─".repeat(120));
    assert_eq!(wide[5], default_row);
    assert_eq!(wide[7], format!("> {id:<27}{note}  (now)"));
    assert_eq!(wide[22], "─".repeat(120));
}

#[test]
fn a_row_longer_than_78_columns_loses_the_end_of_its_note_and_never_its_tag() {
    let mut screen = region_form("ewr");
    screen.key(press(' '));
    // `ewr` is the value in the field, `sgp` the settings' default, `abc` neither.
    let long = ["ewr", "sgp", "abc"].map(|id| Listed {
        id: id.to_owned(),
        note: "n".repeat(100),
        group: None,
        warning: None,
    });

    screen.on(Msg::Listed(
        Wanted::Regions { network: None },
        Ok(long.to_vec()),
    ));

    let shown = rows(&screen, 80, 24);
    let cut = |arrow: &str, id: &str, tag: &str| {
        let front = format!("{arrow}{id:<16}");
        let note = "n".repeat(78 - front.chars().count() - tag.chars().count() - 1);
        format!("{front}{note}…{tag}")
    };
    assert_eq!(shown[4], cut("> ", "ewr", "  (now)"));
    assert_eq!(shown[5], cut("  ", "sgp", "  (default)"));
    assert_eq!(shown[6], cut("  ", "abc", ""));
}

#[test]
fn ctrl_c_quits_from_the_waiting_and_the_shown_list() {
    let mut waiting = region_form("sgp");
    waiting.key(press(' '));
    let mut on_show = region_form("sgp");
    on_show.key(press(' '));
    on_show.on(Msg::Listed(
        Wanted::Regions { network: None },
        Ok(regions()),
    ));

    for mut screen in [waiting, on_show] {
        assert!(is_quit(screen.key(ctrl('c'))));
    }
}

#[test]
fn keys_that_mean_nothing_to_the_waiting_or_the_shown_list_change_nothing() {
    let mut waiting = region_form("sgp");
    waiting.key(press(' '));
    let mut on_show = region_form("sgp");
    on_show.key(press(' '));
    on_show.on(Msg::Listed(
        Wanted::Regions { network: None },
        Ok(regions()),
    ));

    for (case, mut screen, keys) in [
        (
            "waiting",
            waiting,
            [
                press('x'),
                key(KeyCode::Tab),
                key(KeyCode::Enter),
                key(KeyCode::Down),
            ],
        ),
        (
            "shown",
            on_show,
            [
                press('x'),
                key(KeyCode::Tab),
                key(KeyCode::Left),
                press(' '),
            ],
        ),
    ] {
        let before = text(&screen);
        for k in keys {
            assert!(is_stay(screen.key(k)), "{case}");
            assert_eq!(text(&screen), before, "{case}");
        }
    }
}

// One event of an order: a key or an answer, and the step it must return (none, but for the key
// that opens a list).
struct Event {
    act: Box<dyn Fn(&mut Screen) -> Step>,
    asks: Option<Wanted>,
}

fn pressed(code: KeyEvent) -> Event {
    Event {
        act: Box::new(move |screen| screen.key(code)),
        asks: None,
    }
}

fn opens(wanted: Wanted) -> Event {
    Event {
        asks: Some(wanted),
        ..pressed(press(' '))
    }
}

fn answer(wanted: Wanted, rows: Vec<Listed>) -> Event {
    Event {
        act: Box::new(move |screen| {
            screen.on(Msg::Listed(wanted.clone(), Ok(rows.clone())));
            Step::Stay
        }),
        asks: None,
    }
}

#[test]
fn the_lists_change_the_forms_values_only_by_enter_and_only_in_the_field_they_came_from() {
    let (tab, esc, up, down, enter) = (
        || pressed(key(KeyCode::Tab)),
        || pressed(key(KeyCode::Esc)),
        || pressed(key(KeyCode::Up)),
        || pressed(key(KeyCode::Down)),
        || pressed(key(KeyCode::Enter)),
    );
    let open = || opens(Wanted::Regions { network: None });
    let open_sizes = |region: &str| opens(sizes_of(region));
    let region_list = || answer(Wanted::Regions { network: None }, regions());
    let size_list = |region: &str| answer(sizes_of(region), sizes());
    let size = "vc2-1c-2gb";
    let orders: Vec<(&str, Vec<Event>, String)> = vec![
        (
            "Esc on the regions leaves the form as it was",
            vec![tab(), open(), region_list(), esc()],
            form_page(HINT, "sgp_", size, &[]),
        ),
        (
            "Enter picks the row above the current one",
            vec![tab(), open(), region_list(), up(), enter()],
            form_page(HINT, "ewr_", size, &[]),
        ),
        (
            "Up on the first row stays on it and Enter picks it",
            vec![tab(), open(), region_list(), up(), up(), enter()],
            form_page(HINT, "ewr_", size, &[]),
        ),
        (
            "Down on the last row stays on it and Enter picks it",
            vec![tab(), open(), region_list(), down(), enter()],
            form_page(HINT, "sgp_", size, &[]),
        ),
        (
            "Down moves to the row below",
            vec![tab(), open(), region_list(), up(), down(), enter()],
            form_page(HINT, "sgp_", size, &[]),
        ),
        (
            "a second answer for the list shown changes nothing",
            vec![tab(), open(), region_list(), up(), region_list(), enter()],
            form_page(HINT, "ewr_", size, &[]),
        ),
        (
            "an answer after Esc changes nothing",
            vec![tab(), open(), esc(), region_list()],
            form_page(HINT, "sgp_", size, &[]),
        ),
        (
            "an answer for the regions while the sizes are waited for changes nothing",
            vec![
                tab(),
                open(),
                esc(),
                tab(),
                open_sizes("sgp"),
                region_list(),
            ],
            reading("size", "sizes in region sgp"),
        ),
        (
            "an answer for the sizes of another region changes nothing",
            vec![tab(), tab(), open_sizes("sgp"), size_list("ewr")],
            reading("size", "sizes in region sgp"),
        ),
        (
            "Enter on a size picks it for Size and keeps the focus there",
            vec![
                tab(),
                tab(),
                open_sizes("sgp"),
                size_list("sgp"),
                up(),
                enter(),
            ],
            form_page(HINT, "sgp", "vc2-1c-512mb_", &[]),
        ),
        (
            "Esc on the sizes leaves Size as it was",
            vec![tab(), tab(), open_sizes("sgp"), size_list("sgp"), esc()],
            form_page(HINT, "sgp", "vc2-1c-2gb_", &[]),
        ),
    ];
    for (case, events, expected) in orders {
        let mut screen = prefilled_form();

        for (n, event) in events.iter().enumerate() {
            let step = (event.act)(&mut screen);

            match &event.asks {
                None => assert!(is_stay(step), "{case}: event {n}"),
                Some(wanted) => assert!(
                    matches!(&step, Step::List(asked) if asked == wanted),
                    "{case}: event {n}: {step:?}"
                ),
            }
        }

        assert_eq!(text(&screen), expected, "{case}");
    }
}

#[test]
fn a_region_picked_that_has_no_network_says_so_on_the_form_keeps_it_and_the_form_goes_on() {
    let why = "no private network named \"orchard-net\" in region ewr: make one there at Vultr, with that name and a NAT gateway";
    let mut rows_read = regions();
    rows_read[0].warning = Some(why.to_owned());
    let mut screen = region_form("sgp");
    let Step::List(wanted) = screen.key(press(' ')) else {
        panic!("expected the list");
    };
    screen.on(Msg::Listed(wanted, Ok(rows_read)));
    screen.key(key(KeyCode::Up));
    screen.key(key(KeyCode::Enter));

    let shown = text(&screen);
    let said = shown.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(shown.contains("> Region    ewr_"), "{shown}");
    assert!(said.contains(why), "{shown}");

    // The form is still filled in, and the warning stays while the region does.
    screen.key(key(KeyCode::Tab));
    let still = text(&screen);
    assert!(still.contains("no private network named"), "{still}");

    let mut other = region_form("sgp");
    let Step::List(wanted) = other.key(press(' ')) else {
        panic!("expected the list");
    };
    other.on(Msg::Listed(wanted, Ok(regions())));
    other.key(key(KeyCode::Enter));
    assert!(!text(&other).contains("no network"), "{}", text(&other));
}
