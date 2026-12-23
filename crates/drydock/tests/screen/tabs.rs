//! The tabs Cloud and Local: Tab between them where the tabs are drawn, the Local page and its
//! keys, and Cloud's page going on behind Local.

use crossterm::event::KeyCode;
use drydock::screen::{Msg, Screen, Selected};
use drydock_core::types::{AppName, ServerName};

use super::home::{orchard, orchard_page, shown};
use super::*;

fn local_page() -> String {
    let rule = rule();
    page(
        &[
            " drydock     Cloud   [Local]                                           this Mac",
            &rule,
            "  This Mac's toolchain will be shown here.",
        ],
        "Tab cloud   q quit",
    )
}

fn tab() -> crossterm::event::KeyEvent {
    key(KeyCode::Tab)
}

#[test]
fn tab_shows_the_local_page_and_tab_again_the_cloud_page_as_it_was_left() {
    let mut screen = shown(orchard());
    screen.key(key(KeyCode::Down));
    let cloud = text(&screen);

    let to_local = screen.key(tab());
    let local = (text(&screen), screen.selected());
    let to_cloud = screen.key(tab());

    assert!(is_stay(to_local) && is_stay(to_cloud));
    assert_eq!(local, (local_page(), None));
    assert_eq!(text(&screen), cloud);
    assert_eq!(
        screen.selected(),
        Some(Selected::App(
            ServerName::try_from("orchard".to_owned()).unwrap(),
            AppName::try_from("tally".to_owned()).unwrap(),
        ))
    );
}

#[test]
fn on_the_local_page_only_tab_q_and_ctrl_c_do_anything() {
    let mut screen = shown(orchard());
    screen.key(tab());
    let keys = [
        press('n'),
        press('a'),
        press('t'),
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
        assert_eq!(text(&screen), local_page(), "{event:?}");
    }
    screen.key(tab());
    assert_eq!(text(&screen), orchard_page());
    screen.key(tab());
    assert!(is_quit(screen.key(press('q'))));
    assert!(is_quit(screen.key(ctrl('c'))));
}

#[test]
fn the_local_page_is_reachable_while_unlocking_and_after_a_failed_unlock() {
    let mut failing = unlock();
    failed(&mut failing);
    let pages: [(&str, Screen); 2] = [("waiting", unlock()), ("failed", failing)];

    for (case, mut screen) in pages {
        let cloud = text(&screen);

        assert!(is_stay(screen.key(tab())), "{case}");
        assert_eq!(text(&screen), local_page(), "{case}");
        screen.key(tab());
        assert_eq!(text(&screen), cloud, "{case}");
    }
}

#[test]
fn the_unlock_goes_on_behind_the_local_page() {
    let mut counting = unlock();
    counting.key(tab());
    let mut finishing = unlock();
    finishing.key(tab());

    counting.on(waiting(3.0));
    finishing.on(Msg::Unlocked(Ok(Some(drydock::screen::Home {
        vault: VAULT.to_owned(),
        ..orchard()
    }))));

    assert_eq!(text(&counting), local_page());
    assert_eq!(text(&finishing), local_page());
    counting.key(tab());
    finishing.key(tab());
    assert!(rows(&counting, 80, 24)[4].ends_with("(3 s left)"));
    assert_eq!(text(&finishing), orchard_page());
}
