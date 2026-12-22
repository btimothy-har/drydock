//! The add form's Private and Public switches: where the arrows act, what the key bar names, and
//! how a long address is cut.

use crossterm::event::KeyCode;

use super::apps::{form_on, form_with};
use super::*;

#[test]
fn the_arrows_act_only_on_public_while_it_is_on() {
    let (tab, back, space) = (key(KeyCode::Tab), key(KeyCode::BackTab), press(' '));
    let (left, right) = (key(KeyCode::Left), key(KeyCode::Right));
    let table = [
        (
            "private with public on",
            vec![tab, tab, tab, space, back, left, tab],
        ),
        (
            "public off, then on",
            vec![tab, tab, tab, right, left, left, space],
        ),
    ];
    for (case, keys) in table {
        let mut screen = form_with(&["example.test", "other.test"]);
        type_text(&mut screen, "loom");
        for code in keys {
            screen.key(code);
        }

        let shown = rows(&screen, 80, 24);
        assert_eq!(
            shown[4], "  Private       [x]  loom.example-tailnet.ts.net",
            "{case}"
        );
        assert_eq!(
            shown[5], "  Public        [x]  loom.example.test   ‹ 1 of 2 ›",
            "{case}"
        );
    }
}

#[test]
fn the_key_bar_names_space_and_the_arrows_only_where_they_act() {
    let space = "  Tab next field   Space on/off   Enter review   Esc cancel";
    let arrows = "  Tab next field   Space on/off   ←/→ domain   Enter review   Esc cancel";
    let neither = "  Tab next field   Enter review   Esc cancel";
    let table = [
        ("app name", vec![], 0, &["a.test", "b.test"][..], neither),
        ("port", vec![], 1, &["a.test", "b.test"], neither),
        ("private", vec![], 2, &["a.test", "b.test"], space),
        ("public with no domain", vec![], 3, &[], neither),
        ("public off", vec![], 3, &["a.test", "b.test"], space),
        (
            "public on with one domain",
            vec![press(' ')],
            3,
            &["a.test"],
            space,
        ),
        (
            "private with public on and several domains",
            vec![press(' '), key(KeyCode::BackTab)],
            3,
            &["a.test", "b.test"],
            space,
        ),
        (
            "public on with several",
            vec![press(' ')],
            3,
            &["a.test", "b.test"],
            arrows,
        ),
    ];
    for (case, keys, tabs, domains, bar) in table {
        let mut screen = form_with(domains);
        for _ in 0..tabs {
            screen.key(key(KeyCode::Tab));
        }
        for code in keys {
            screen.key(code);
        }

        assert_eq!(rows(&screen, 80, 24)[23], bar, "{case}");
    }
}

#[test]
fn an_address_wider_than_the_page_is_cut_with_an_ellipsis_and_the_domain_count_stays_whole() {
    let tailnet = format!("{}.ts.net", "b".repeat(40));
    let domain = format!("{}.test", "c".repeat(50));
    let mut screen = form_on(&tailnet, &[&domain, "other.test"]);
    type_text(&mut screen, &"a".repeat(21));
    for _ in 0..3 {
        screen.key(key(KeyCode::Tab));
    }
    screen.key(press(' '));

    let shown = rows(&screen, 80, 24);

    assert_eq!(
        shown[4],
        format!(
            "  Private       [x]  {}.{}…",
            "a".repeat(21),
            "b".repeat(32)
        )
    );
    assert_eq!(
        shown[5],
        format!(
            "  Public        [x]  {}.{}…   ‹ 1 of 2 ›",
            "a".repeat(21),
            "c".repeat(19)
        )
    );
}
