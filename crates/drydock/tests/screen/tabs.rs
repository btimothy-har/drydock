//! The tabs Cloud and Local: Tab between them where the tabs are drawn, the Local page and its
//! keys, and Cloud's page going on behind Local.

use crossterm::event::KeyCode;
use drydock::screen::Msg;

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

#[test]
fn tab_shows_the_local_page_and_tab_again_the_cloud_page_as_it_was_left() {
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

        assert!(is_stay(to_local) && is_stay(to_cloud), "{case}");
        assert_eq!(local, local_page(), "{case}");
        assert_eq!(text(&screen), cloud, "{case}");
    }
}

#[test]
fn on_the_local_page_only_tab_q_and_ctrl_c_do_anything() {
    let mut screen = shown(orchard());
    screen.key(key(KeyCode::Down));
    let cloud = text(&screen);
    screen.key(key(KeyCode::Tab));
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

    assert_eq!(text(&counting), local_page());
    assert_eq!(text(&finishing), local_page());
    counting.key(key(KeyCode::Tab));
    finishing.key(key(KeyCode::Tab));
    assert!(rows(&counting, 80, 24)[4].ends_with("(3 s left)"));
    assert_eq!(text(&finishing), orchard_page());
}
