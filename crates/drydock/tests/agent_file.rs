//! 1Password's SSH agent file: when it already offers the vault drydock, what a Mac that does not
//! has to add, and what writing it touches. Over a stand-in HOME, never the real one.

mod support;

use std::fs;
use std::os::unix::fs::PermissionsExt;

use drydock::agent_file::{Change, has_vault, pending};
use support::Scratch;

const ENTRY: &str = "[[ssh-keys]]\nvault = \"drydock\"\n";
const MADE: &str = "[[ssh-keys]]\nvault = \"Private\"\n\n[[ssh-keys]]\nvault = \"drydock\"\n";
const FILE: &str = ".config/1Password/ssh/agent.toml";

fn file_with(home: &Scratch, text: &[u8]) {
    let path = home.path(FILE);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

#[test]
fn only_a_line_that_reads_vault_equals_the_vault_offers_it() {
    let cases = [
        ("vault = \"drydock\"\n", "drydock", true),
        ("[[ssh-keys]]\n  vault=\"drydock\"  \n", "drydock", true),
        (
            "[[ssh-keys]]\nvault = \"Private\"\n\n[[ssh-keys]]\nvault\t=   \"drydock\"\n",
            "drydock",
            true,
        ),
        ("vault = \"ops\"\n", "ops", true),
        ("vault = \"ops\"\n", "drydock", false),
        ("vault = \"drydock-2\"\n", "drydock", false),
        ("# vault = \"drydock\"\n", "drydock", false),
        ("[[ssh-keys]]\nitem = \"drydock\"\n", "drydock", false),
        ("", "drydock", false),
    ];

    for (text, vault, offered) in cases {
        assert_eq!(has_vault(text, vault), offered, "{text:?} {vault}");
    }
}

#[test]
fn a_file_that_offers_another_vault_is_told_to_add_the_vault_in_use() {
    let home = Scratch::new();
    file_with(&home, ENTRY.as_bytes());

    let change = pending(&home.0, "ops").unwrap().unwrap();

    assert_eq!(
        (change.vault.as_str(), change.text.as_str(), change.creates),
        ("ops", "\n[[ssh-keys]]\nvault = \"ops\"\n", false)
    );
}

#[test]
fn a_mac_without_the_entry_is_told_what_to_add_and_one_with_it_is_left_alone() {
    type Case<'a> = (&'a str, Option<&'a [u8]>, Option<(&'a str, bool)>);
    let cases: [Case; 5] = [
        ("no file", None, Some((MADE, true))),
        (
            "a file without it",
            Some(b"[[ssh-keys]]\nvault = \"Private\"\n"),
            Some(("\n[[ssh-keys]]\nvault = \"drydock\"\n", false)),
        ),
        (
            "a last line without its newline",
            Some(b"[[ssh-keys]]\nvault = \"Private\""),
            Some(("\n\n[[ssh-keys]]\nvault = \"drydock\"\n", false)),
        ),
        ("a file with it", Some(ENTRY.as_bytes()), None),
        ("an empty file", Some(b""), Some((MADE, false))),
    ];

    for (case, existing, expected) in cases {
        let home = Scratch::new();
        if let Some(text) = existing {
            file_with(&home, text);
        }

        let change = pending(&home.0, "drydock").unwrap();

        let seen = change.map(|change| (change.text, change.creates, change.path));
        let expected = expected.map(|(text, creates)| (text.to_owned(), creates, home.path(FILE)));
        assert_eq!(seen, expected, "{case}");
    }
}

#[test]
fn a_file_that_cannot_be_read_is_an_error_and_so_there_is_nothing_to_write() {
    type Case<'a> = (&'a str, fn(&Scratch), &'a str);
    let cases: [Case; 2] = [
        (
            "not text",
            |home| file_with(home, &[0xff, 0xfe, 0x00]),
            "stream did not contain valid UTF-8",
        ),
        (
            "a folder",
            |home| fs::create_dir_all(home.path(FILE)).unwrap(),
            "Is a directory (os error 21)",
        ),
    ];

    for (case, setup, message) in cases {
        let home = Scratch::new();
        setup(&home);

        let error = pending(&home.0, "drydock").unwrap_err();

        assert_eq!(error.message, message, "{case}");
    }
}

#[test]
fn writing_makes_the_private_folders_and_file_and_then_nothing_is_pending() {
    let home = Scratch::new();
    let change = pending(&home.0, "drydock").unwrap().unwrap();

    change.write().unwrap();

    assert_eq!(fs::read_to_string(home.path(FILE)).unwrap(), MADE);
    let mode = |path: &str| fs::metadata(home.path(path)).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        (
            mode(".config/1Password/ssh"),
            mode(".config/1Password"),
            mode(FILE)
        ),
        (0o700, 0o700, 0o600)
    );
    assert!(pending(&home.0, "drydock").unwrap().is_none());
}

#[test]
fn writing_a_file_that_is_a_link_to_nothing_says_that_and_leaves_the_link() {
    let home = Scratch::new();
    let gone = home.path("gone/agent.toml");
    let path = home.path(FILE);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&gone, &path).unwrap();
    let change = pending(&home.0, "drydock").unwrap().unwrap();

    let error = change.write().unwrap_err();

    assert_eq!(
        error.message,
        "it is a link to a file that is not there: make that file or remove the link, then run drydock again"
    );
    assert_eq!(fs::read_link(&path).unwrap(), gone);
}

#[test]
fn writing_adds_to_the_end_and_leaves_every_byte_before_it_as_it_was() {
    let home = Scratch::new();
    let before: &[u8] =
        b"# mine\n[[ssh-keys]]\nvault = \"Private\"\n\n\t# a tab and no final newline";
    file_with(&home, before);
    fs::set_permissions(home.path(FILE), fs::Permissions::from_mode(0o640)).unwrap();
    let change: Change = pending(&home.0, "drydock").unwrap().unwrap();

    change.write().unwrap();

    let after = fs::read(home.path(FILE)).unwrap();
    assert_eq!(
        after,
        [before, b"\n\n[[ssh-keys]]\nvault = \"drydock\"\n"].concat()
    );
    assert_eq!(
        fs::metadata(home.path(FILE)).unwrap().permissions().mode() & 0o777,
        0o640
    );
    assert!(pending(&home.0, "drydock").unwrap().is_none());
}
