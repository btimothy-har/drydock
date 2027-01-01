//! What Tab offers on a line that begins with `drydock`, in a real bash and a real zsh that read
//! the script the built program prints.

use std::process::Command;

// Each row is the line up to the cursor, and what is offered there.
const ROWS: [(&str, &str); 14] = [
    (
        "drydock ",
        "list server app storage toolchain update completion help",
    ),
    ("drydock st", "storage"),
    ("drydock --", "--version --help"),
    (
        "drydock help ",
        "list server app storage toolchain update completion help",
    ),
    ("drydock server ", "new update restart destroy"),
    ("drydock help app a", "add address"),
    (
        "drydock server destroy test1 --",
        "--purge --dry-run --yes --json --help",
    ),
    ("drydock storage destroy --", "--dry-run --json --help"),
    ("drydock server new --s", "--size --storage --standard"),
    ("drydock toolchain --local --p", "--profile --package"),
    // A name or a value belongs here.
    ("drydock server destroy ", ""),
    ("drydock app add test1 web --port -", ""),
    ("drydock storage ne data ", ""),
    ("drydock nope --", ""),
];

// Asks as the shell does when Tab is pressed.
const BASH: &str = r#"
COMP_WORDS=("$@"); COMP_CWORD=$(($# - 1))
_drydock
echo "${COMPREPLY[*]}"
"#;

// The same. Only a line editor can take the words, so what is handed to it is printed, as far as
// it fits what is typed.
const ZSH: &str = r#"
compdef() { [[ "$*" == "_drydock drydock" ]] || echo "compdef $*"; }
eval "$SCRIPT"
compadd() { shift; print -r -- ${(M)@:#${words[CURRENT]}*}; }
words=("$@"); CURRENT=$#
_drydock
"#;

fn script(shell: &str) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_drydock"))
        .args(["completion", shell])
        .env("PATH", "")
        .output()
        .unwrap();
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

// What the shell offers for each row. Its PATH is empty, so that a program it started would fail
// and say so.
fn offers(shell: &str, args: &[&str], ask: &str) {
    let script = script(shell);
    for (line, offered) in ROWS {
        let out = Command::new(shell)
            .args(args)
            .arg(ask)
            .arg(shell)
            .args(line.split(' '))
            .env("SCRIPT", &script)
            .output()
            .unwrap_or_else(|e| panic!("this test needs {shell}: {e}"));

        let said = String::from_utf8_lossy(&out.stdout);
        assert_eq!(said.trim_end(), offered, "{shell}: {line:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "",
            "{shell}: {line:?}"
        );
    }
}

#[test]
fn tab_in_bash_offers_commands_and_flags_and_starts_nothing() {
    let ask = format!("PATH=; eval \"$SCRIPT\"{BASH}");
    offers("bash", &["--norc", "-c"], &ask);
}

#[test]
fn tab_in_zsh_offers_commands_and_flags_and_starts_nothing() {
    offers("zsh", &["-f", "-c"], &format!("PATH={ZSH}"));
}
