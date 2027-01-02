//! The pictures of the manual: pages of the screen, each opened with the keys a person presses,
//! over made-up data.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crossterm::event::KeyCode;
use drydock::model::Defaults;
use drydock::screen::{Home, Screen};
use drydock_core::types::{Hostname, VendorWord};

use super::home::shown;
use super::svg::picture;
use super::*;

/// Every picture: the name of its file in `docs/pictures/`, and the page it shows.
fn pictures() -> Vec<(&'static str, Screen)> {
    vec![("new-server", new_server())]
}

/// The Cloud tab right after the first start, with nothing on it.
fn empty_cloud() -> Home {
    let word = |word: &str| VendorWord::try_from(word.to_owned()).unwrap();
    Home {
        vault: "drydock".to_owned(),
        defaults: Some(Defaults {
            region: word("sgp"),
            size: word("vc2-1c-2gb"),
        }),
        tailnet: Some(Hostname::try_from("tailnet.example.com".to_owned()).unwrap()),
        cloudflare_item: true,
        ..Home::default()
    }
}

fn press_all(screen: &mut Screen, codes: &[KeyCode]) {
    for code in codes {
        screen.key(key(*code));
    }
}

fn new_server() -> Screen {
    let mut screen = shown(empty_cloud());
    screen.key(press('n'));
    type_text(&mut screen, "test1");
    // Storage: a new volume, of 50 GB.
    press_all(&mut screen, &[KeyCode::Tab; 3]);
    screen.key(press(' '));
    press_all(&mut screen, &[KeyCode::Down, KeyCode::Enter]);
    press_all(&mut screen, &[KeyCode::Backspace; 2]);
    type_text(&mut screen, "50");
    screen
}

fn docs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs")
}

/// With `DRYDOCK_WRITE_DOCS` set, it writes the pictures instead.
#[test]
fn the_manual_s_pictures_are_what_the_screen_draws() {
    let folder = docs().join("pictures");
    if std::env::var_os("DRYDOCK_WRITE_DOCS").is_some() {
        fs::create_dir_all(&folder).unwrap();
        for (name, screen) in pictures() {
            fs::write(folder.join(format!("{name}.svg")), picture(&screen)).unwrap();
        }
        return;
    }
    let differ: Vec<&str> = (pictures().iter())
        .filter(|(name, screen)| {
            let held = fs::read_to_string(folder.join(format!("{name}.svg")));
            held.ok() != Some(picture(screen))
        })
        .map(|(name, _)| *name)
        .collect();
    assert!(
        differ.is_empty(),
        "these pictures in docs/pictures/ differ from the screen: {differ:?}. Write them with: \
         DRYDOCK_WRITE_DOCS=1 cargo test --locked --test screen pictures"
    );
}

fn markdown_under(folder: &Path) -> Vec<String> {
    let mut pages = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            pages.extend(markdown_under(&path));
        } else if path.extension().is_some_and(|extension| extension == "md") {
            pages.push(fs::read_to_string(path).unwrap());
        }
    }
    pages
}

#[test]
fn every_picture_in_the_manual_is_drawn_here_and_shown_on_one_page_with_words_for_it() {
    let drawn: Vec<String> = (pictures().iter())
        .map(|(name, _)| format!("{name}.svg"))
        .collect();
    let files: BTreeSet<String> = fs::read_dir(docs().join("pictures"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(files, drawn.iter().cloned().collect());

    // The name of each picture that has words, as often as a page shows it.
    let mut shown: Vec<String> = Vec::new();
    for page in markdown_under(&docs()) {
        for image in page.split("![").skip(1) {
            let (words, rest) = image.split_once("](").unwrap();
            let (path, _) = rest.split_once(')').unwrap();
            assert!(!words.trim().is_empty(), "{path} has no words");
            shown.push(path.rsplit('/').next().unwrap().to_owned());
        }
    }
    shown.sort();
    let mut wanted = drawn;
    wanted.sort();
    assert_eq!(shown, wanted);
}
