//! The tabs Cloud and Local: Tab between them where the tabs are drawn, Local's keys, and Cloud's
//! page going on behind Local.

use crossterm::event::KeyCode;
use drydock::screen::{Msg, Step};

use super::home::{orchard, orchard_page, shown};
use super::local::{BAR, HEADER, on_local, this_mac};
use super::*;

// Local before this Mac is read.
fn reading_page() -> String {
    page(
        &[HEADER, &rule(), "  Reading this Mac …"],
        "Tab cloud   q quit",
    )
}

#[test]
fn tab_shows_local_asks_for_this_mac_and_tab_again_shows_cloud_as_left() {
    let mut marked = shown(orchard());
    marked.key(key(KeyCode::Down));
    let mut failing = unlock();
    failed(&mut failing);
    let pages = [
        ("home, the mark moved", marked),
        ("unlocking", unlock()),
        ("failed unlock", failing),
    ];

    for (case, mut screen) in pages {
        let cloud = text(&screen);

        let to_local = screen.key(key(KeyCode::Tab));
        let local = text(&screen);
        let to_cloud = screen.key(key(KeyCode::Tab));

        assert!(matches!(to_local, Step::ReadMac), "{case}");
        assert!(is_stay(to_cloud), "{case}");
        assert_eq!(local, reading_page(), "{case}");
        assert_eq!(text(&screen), cloud, "{case}");
    }
}

#[test]
fn on_the_local_page_only_its_keys_do_anything() {
    let mut screen = shown(orchard());
    screen.key(key(KeyCode::Down));
    let cloud = text(&screen);
    let mut screen = on_local(screen, this_mac());
    let local = text(&screen);
    assert!(local.ends_with(BAR));
    let keys = [
        press('n'),
        press('a'),
        press('D'),
        press('x'),
        press('r'),
        press('c'),
        press('j'),
        press('k'),
        key(KeyCode::Enter),
        key(KeyCode::Esc),
        key(KeyCode::Up),
        key(KeyCode::Down),
    ];

    for event in keys {
        assert!(is_stay(screen.key(event)), "{event:?}");
        assert_eq!(text(&screen), local, "{event:?}");
    }
    // None of them reached Cloud's page or moved its mark, still on the app.
    screen.key(key(KeyCode::Tab));
    assert_eq!(text(&screen), cloud);
    screen.key(key(KeyCode::Tab));
    assert!(is_quit(screen.key(press('q'))));
    assert!(is_quit(screen.key(ctrl('c'))));
}

#[test]
fn the_unlock_goes_on_behind_the_local_page() {
    let mut counting = unlock();
    counting.key(key(KeyCode::Tab));
    let mut finishing = unlock();
    finishing.key(key(KeyCode::Tab));

    counting.on(waiting(3.0));
    finishing.on(Msg::Unlocked(Ok(Some(drydock::screen::Home {
        vault: VAULT.to_owned(),
        ..orchard()
    }))));

    assert_eq!(text(&counting), reading_page());
    assert_eq!(text(&finishing), reading_page());
    counting.key(key(KeyCode::Tab));
    finishing.key(key(KeyCode::Tab));
    assert!(rows(&counting, 80, 24)[4].ends_with("(3 s left)"));
    assert_eq!(text(&finishing), orchard_page());
}
