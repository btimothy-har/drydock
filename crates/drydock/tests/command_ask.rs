//! The one question a plain command may ask, and only on a terminal.

use std::io::Cursor;

use drydock::commands::ask::confirm;

fn asked(yes: bool, terminal: bool, input: &str) -> (Result<bool, String>, String, usize) {
    let mut out = Vec::new();
    let mut cursor = Cursor::new(input.as_bytes().to_vec());
    let answer = confirm("Go on?", yes, terminal, &mut cursor, &mut out);
    let read = cursor.position() as usize;
    (
        answer.map_err(|e| e.message),
        String::from_utf8(out).unwrap(),
        read,
    )
}

#[test]
fn a_yes_on_the_command_line_asks_nothing() {
    assert_eq!(asked(true, false, "n\n"), (Ok(true), String::new(), 0));
    assert_eq!(asked(true, true, "n\n"), (Ok(true), String::new(), 0));
}

#[test]
fn without_a_terminal_and_without_a_yes_nothing_is_asked_and_it_fails() {
    let (answer, out, read) = asked(false, false, "y\n");

    assert_eq!(
        answer,
        Err(
            "nothing was done: there is no terminal to ask \"Go on?\"; run it with --yes"
                .to_owned()
        )
    );
    assert_eq!((out.as_str(), read), ("", 0));
}

#[test]
fn on_a_terminal_one_line_is_read_and_only_a_yes_is_a_yes() {
    let cases = [
        ("y\n", true),
        ("yes\n", true),
        ("Y\n", true),
        (" YES \n", true),
        ("n\n", false),
        ("\n", false),
        ("", false),
        ("yeah\n", false),
        ("y\nn\n", true),
        ("n\ny\n", false),
    ];

    for (input, want) in cases {
        let (answer, out, read) = asked(false, true, input);

        assert_eq!(answer, Ok(want), "{input:?}");
        assert_eq!(
            read,
            input.find('\n').map_or(input.len(), |i| i + 1),
            "{input:?}"
        );
        assert_eq!(out, "Go on? [y/N] ", "{input:?}");
    }
}
