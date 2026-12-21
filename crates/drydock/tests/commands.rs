//! A command line either calls the screen or runs one plain command. A command and the screen
//! answer with the error that names them and what they were given, so the result says who ran.

use drydock::commands::{Command, dispatch};
use drydock_core::error::{Error, Result};

const TABLE: &[Command] = &[Command {
    name: "server",
    run: |args| Err(Error::failure(format!("server {}", args.join(" ")))),
}];

fn dispatched(line: &str) -> Result<()> {
    let words: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
    dispatch(&words, TABLE, || Err(Error::failure("screen")))
}

#[test]
fn no_words_call_the_screen_and_no_command() {
    assert_eq!(dispatched(""), Err(Error::failure("screen")));
}

#[test]
fn a_known_word_runs_its_command_with_the_rest_and_not_the_screen() {
    for (line, ran) in [
        ("server new orchard", "server new orchard"),
        ("server", "server "),
    ] {
        assert_eq!(dispatched(line), Err(Error::failure(ran)), "{line}");
    }
}

#[test]
fn an_unknown_word_is_a_usage_error_that_runs_nothing() {
    for word in ["frobnicate", "serve", "servers", "--base"] {
        let said = format!("unknown command \"{word}\"");

        assert_eq!(dispatched(word), Err(Error::usage(said)));
    }
}

#[test]
fn an_error_reaches_the_caller_with_its_control_characters_replaced() {
    // (line, the error it ends in): a command's own, and the usage error that names the word.
    let rows = [
        (
            "server new \u{1b}[31mor",
            Error::failure("server new ?[31mor"),
        ),
        ("\u{1b}[31mx", Error::usage("unknown command \"?[31mx\"")),
    ];
    for (line, said) in rows {
        assert_eq!(dispatched(line), Err(said), "{line:?}");
    }
}
