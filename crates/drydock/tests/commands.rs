//! A command line calls the screen, prints help or runs one command. The screen answers with an
//! error that names it, and each line here ends before its command reads or starts anything.

use drydock::commands::dispatch;
use drydock_core::error::{Error, Result};

fn dispatched(line: &str) -> Result<()> {
    let words: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
    dispatch(&words, || Err(Error::failure("screen")))
}

#[test]
fn no_words_call_the_screen() {
    assert_eq!(dispatched(""), Err(Error::failure("screen")));
}

#[test]
fn an_unknown_command_names_the_nearest_one_and_where_the_commands_are_listed() {
    let all = "drydock help lists every command.";
    let server = "drydock help server lists its commands.";
    let app = "drydock help app lists its commands.";
    // (line, the words that name no command, the nearest, where to read on)
    let rows = [
        ("sever", "sever", Some("server"), server),
        ("serve new orchard", "serve", Some("server"), server),
        ("esrver", "esrver", Some("server"), server),
        ("upgrde", "upgrde", Some("update"), all),
        ("--versoin", "--versoin", Some("--version"), all),
        ("frobnicate", "frobnicate", None, all),
        ("--base", "--base", None, all),
        ("app ad", "app ad", Some("app add"), app),
        (
            "app --port 80 adress orchard web",
            "app adress",
            Some("app address"),
            app,
        ),
        ("app restart orchard", "app restart", None, app),
        // What is near in another group is no command of this one.
        ("app grow", "app grow", None, app),
        ("help sever", "sever", Some("server"), server),
        (
            "server destory orchard --help",
            "server destory",
            Some("server destroy"),
            server,
        ),
        ("\u{1b}[31mx", "?[31mx", None, all),
    ];
    for (line, named, near, more) in rows {
        let hint = near.map_or(String::new(), |near| format!(". Did you mean \"{near}\"?"));
        let said = format!("unknown command \"{named}\"{hint}\n{more}");

        assert_eq!(dispatched(line), Err(Error::usage(said)), "{line:?}");
    }
}

#[test]
fn a_mistake_in_a_command_keeps_its_words_and_names_the_help_of_that_command() {
    let rows = [
        (
            "app address orchard web --nope",
            "unknown option --nope\ndrydock app address --help says more.",
        ),
        (
            "server restart",
            "usage: drydock server restart <name> [--dry-run] [--yes] [--json]\n\
             drydock server restart --help says more.",
        ),
        // What follows an unknown flag may be its value, so it is not taken for a command.
        (
            "storage --domain sgp new data 50",
            "unknown option --domain\ndrydock storage new --help says more.",
        ),
        (
            "server --domain example.com",
            "unknown option --domain\ndrydock help server lists its commands.",
        ),
        (
            "storage --nope",
            "unknown option --nope\ndrydock help storage lists its commands.",
        ),
        (
            "list test1",
            "usage: drydock list [--json]\ndrydock list --help says more.",
        ),
        (
            "completion fish",
            "usage: drydock completion (zsh | bash)\ndrydock completion --help says more.",
        ),
        (
            "upgrade --nope",
            "usage: drydock update\ndrydock update --help says more.",
        ),
        (
            "update orchard",
            "drydock update updates drydock on this Mac and takes no name. To update a server: drydock server update orchard\n\
             drydock update --help says more.",
        ),
    ];
    for (line, said) in rows {
        assert_eq!(dispatched(line), Err(Error::usage(said)), "{line}");
    }
}
