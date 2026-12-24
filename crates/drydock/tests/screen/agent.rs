//! The page that offers to add the vault drydock to 1Password's SSH agent file, over a stand-in HOME.

use std::fs;
use std::path::Path;

use drydock::agent_file::pending;

use super::support::Scratch;
use super::*;

// What the worker tells the screen about the file under `home`.
pub fn agent_file(home: &Path) -> Msg {
    Msg::AgentFile(pending(home, "drydock"))
}

const FILE: &str = ".config/1Password/ssh/agent.toml";
const SHOWN: &str = "~/.config/1Password/ssh/agent.toml";
const BAR: &str = "y do it   n not now   ? help";
const MADE: &str = "[[ssh-keys]]\nvault = \"Private\"\n\n[[ssh-keys]]\nvault = \"drydock\"\n";
const PRIVATE_ONLY: &str = "[[ssh-keys]]\nvault = \"Private\"\n";
const ROW: [&str; 3] = [
    "  1.  mac        write    1Password's SSH agent file",
    "                          ~/.config/1Password/ssh/agent.toml: add vault",
    "                          drydock to the keys it offers",
];
const PERSONAL: &str = "  A personal vault not named Private needs its own [[ssh-keys]] entry.";

// The page of a Mac whose file is missing, or whose file lacks the vault, over the plan's frame.
fn agent_page(middle: &[&str], undo: &[&str]) -> String {
    let rule = rule();
    let header = format!(
        " drydock ─ 1Password's SSH agent ─ plan{}1 step",
        " ".repeat(34)
    );
    let mut top = vec![header.as_str(), rule.as_str()];
    top.extend(ROW);
    top.push("");
    top.extend(middle);
    top.push("");
    top.extend(undo);
    top.extend(["", PERSONAL]);
    page(&top, BAR)
}

pub fn made_page() -> String {
    agent_page(
        &[
            "  The file is made with:",
            "    [[ssh-keys]]",
            "    vault = \"Private\"",
            "",
            "    [[ssh-keys]]",
            "    vault = \"drydock\"",
        ],
        &[
            "  Undo: delete the file, or remove the [[ssh-keys]] entry with vault =",
            "  \"drydock\"",
        ],
    )
}

fn added_page() -> String {
    agent_page(
        &[
            "  These lines are added at the end of the file:",
            "",
            "    [[ssh-keys]]",
            "    vault = \"drydock\"",
        ],
        &["  Undo: remove the [[ssh-keys]] entry with vault = \"drydock\" from the file"],
    )
}

fn with_file(home: &Scratch, text: &str) {
    let path = home.path(FILE);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

// A screen on Home that has heard the worker's word about the file under `home`.
fn asked(home: &Scratch) -> Screen {
    let mut screen = unlock();
    found(&mut screen);
    screen.on(agent_file(&home.0));
    screen
}

// What Home is when the screen has gone back to it with `note`, as it comes from the unlock.
fn home_with(note: Option<&str>) -> String {
    let mut screen = unlock();
    screen.on(Msg::Unlocked(Ok(Some(Home {
        vault: VAULT.to_owned(),
        note: note.map(str::to_owned),
        ..Home::default()
    }))));
    text(&screen)
}

#[test]
fn a_mac_without_the_file_or_the_vault_is_shown_what_will_be_written_before_home() {
    let missing = Scratch::new();
    let without = Scratch::new();
    with_file(&without, PRIVATE_ONLY);

    let (made, added) = (asked(&missing), asked(&without));

    assert_eq!(text(&made), made_page());
    assert_eq!(text(&added), added_page());
    assert!(!missing.path(FILE).exists());
    assert_eq!(
        fs::read_to_string(without.path(FILE)).unwrap(),
        PRIVATE_ONLY
    );
}

#[test]
fn the_page_offers_the_vault_the_screen_works_in() {
    let home = Scratch::new();
    with_file(&home, PRIVATE_ONLY);
    let mut screen = unlock();
    found(&mut screen);

    screen.on(Msg::AgentFile(pending(&home.0, "ops")));

    let page = text(&screen);
    assert!(page.contains("    vault = \"ops\""), "{page}");
    assert!(
        page.contains("entry with vault = \"ops\" from the file"),
        "{page}"
    );
    assert!(!page.contains("vault = \"drydock\""), "{page}");
}

#[test]
fn a_mac_that_offers_the_vault_already_goes_straight_to_home() {
    let home = Scratch::new();
    with_file(&home, MADE);

    let screen = asked(&home);

    assert_eq!(text(&screen), home_with(None));
}

#[test]
fn y_writes_the_file_and_goes_to_home_saying_so() {
    let cases = [
        ("no file", None, MADE.to_owned()),
        (
            "a file without the vault",
            Some(PRIVATE_ONLY),
            format!("{PRIVATE_ONLY}\n[[ssh-keys]]\nvault = \"drydock\"\n"),
        ),
    ];

    for (case, existing, written) in cases {
        let home = Scratch::new();
        if let Some(text) = existing {
            with_file(&home, text);
        }
        let mut screen = asked(&home);

        let step = screen.key(press('y'));

        assert!(is_stay(step), "{case}");
        assert_eq!(
            text(&screen),
            home_with(Some(&format!("wrote {SHOWN}"))),
            "{case}"
        );
        assert_eq!(
            fs::read_to_string(home.path(FILE)).unwrap(),
            written,
            "{case}"
        );
    }
}

#[test]
fn a_file_that_cannot_be_written_goes_to_home_saying_why() {
    let home = Scratch::new();
    let mut screen = asked(&home);
    // The folders cannot be made: `.config` is a file.
    fs::write(home.path(".config"), "").unwrap();

    screen.key(press('y'));

    let note = format!("could not write {SHOWN}: Not a directory (os error 20)");
    assert_eq!(text(&screen), home_with(Some(&note)));
}

#[test]
fn n_and_escape_go_to_home_and_leave_the_file_alone() {
    for (case, leave) in [("n", press('n')), ("Esc", key(KeyCode::Esc))] {
        let home = Scratch::new();
        let mut screen = asked(&home);

        assert!(is_stay(screen.key(leave)), "{case}");

        assert_eq!(text(&screen), home_with(None), "{case}");
        assert!(!home.path(FILE).exists(), "{case}");
    }
}

#[test]
fn a_file_that_cannot_be_read_goes_to_home_saying_why() {
    let home = Scratch::new();
    fs::create_dir_all(home.path(FILE)).unwrap();

    let screen = asked(&home);

    let note = format!("could not read {SHOWN}: Is a directory (os error 21)");
    assert_eq!(text(&screen), home_with(Some(&note)));
}

#[test]
fn only_home_takes_the_message() {
    let home = Scratch::new();
    let mut first = unlock();
    missing(&mut first);
    for (case, mut screen) in [("the unlock page", unlock()), ("the first start", first)] {
        let before = text(&screen);

        screen.on(agent_file(&home.0));

        assert_eq!(text(&screen), before, "{case}");
    }
}

#[test]
fn a_note_that_home_already_has_stays_beside_the_one_about_the_file() {
    let home = Scratch::new();
    let mut screen = unlock();
    screen.on(Msg::Unlocked(Ok(Some(Home {
        vault: VAULT.to_owned(),
        note: Some("step 3 failed".to_owned()),
        ..Home::default()
    }))));
    screen.on(agent_file(&home.0));

    screen.key(press('y'));

    let note = format!("step 3 failed; wrote {SHOWN}");
    assert_eq!(text(&screen), home_with(Some(&note)));
}

#[test]
fn question_mark_lists_the_keys_of_the_page_and_any_key_closes_it() {
    let home = Scratch::new();
    let mut screen = asked(&home);

    screen.key(press('?'));
    let help = text(&screen);
    screen.key(press('x'));

    let rule = rule();
    let header = format!(
        " drydock ─ 1Password's SSH agent ─ plan{}1 step",
        " ".repeat(34)
    );
    let expected = page(
        &[
            &header,
            &rule,
            "  Keys on this page",
            "",
            "  y            write the file as shown, then go to Cloud",
            "  n or Esc     go to Cloud and leave the file as it is",
            "  ?            this page; any key closes it",
            "",
            "  Nothing is written before the y.",
        ],
        "Any key closes this page",
    );
    assert_eq!(help, expected);
    assert_eq!(text(&screen), made_page());
}
