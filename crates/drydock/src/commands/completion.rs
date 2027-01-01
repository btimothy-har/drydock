//! `drydock completion`: the script with which a shell completes drydock's commands and flags. It
//! holds all the words, from `COMMANDS`, so a Tab starts no program.

use std::collections::BTreeSet;

use drydock_core::cli::parse as read;
use drydock_core::error::Result;

use super::describe::{COMMANDS, Command, Known};
use super::help::usage;

// `_drydock_words <the words before the cursor, each with a space after it> <the word at it>` sets
// `_drydock_found` to what can stand there. Both shells read it, so it is written in what both
// understand, and macOS's own bash is 3.2.
const BASH: &str = r#"
_drydock() {
  local IFS=$' \n' before=
  [ "$COMP_CWORD" -lt 2 ] || before="${COMP_WORDS[*]:1:COMP_CWORD-1} "
  _drydock_words "$before" "${COMP_WORDS[COMP_CWORD]}"
  COMPREPLY=($(compgen -W "$_drydock_found" -- "${COMP_WORDS[COMP_CWORD]}"))
}
complete -F _drydock drydock"#;

const ZSH: &str = r#"
_drydock() {
  local before=
  (( CURRENT < 3 )) || before="${(j: :)words[2,CURRENT-1]} "
  _drydock_words "$before" "${words[CURRENT]}"
  compadd -- ${=_drydock_found}
}
(( $+functions[compdef] )) || { autoload -Uz compinit && compinit -i; }
compdef _drydock drydock"#;

/// The script of the shell that `args` names.
pub fn script(args: &[String]) -> Result<String> {
    let parsed = read(&Known::of("completion").spec(), args.iter().cloned())?;
    let shell = match (parsed.positionals.iter().map(String::as_str))
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["bash"] => BASH,
        ["zsh"] => ZSH,
        _ => return Err(usage("completion", args)),
    };
    Ok(format!("{}{shell}", words()))
}

fn words() -> String {
    let all = |flags: bool| {
        let mut names: Vec<&str> = (COMMANDS.iter().map(Command::group))
            .filter(|name| name.starts_with('-') == flags)
            .collect();
        names.dedup();
        names
    };
    let valued: BTreeSet<String> = (COMMANDS.iter().flat_map(Command::all_flags))
        .filter(|flag| flag.value.is_some())
        .map(|flag| format!("*\" --{} \"", flag.name))
        .collect();
    let valued = valued.into_iter().collect::<Vec<_>>().join("|");

    let mut cases = vec![
        // What follows such a flag is its value.
        (valued, String::new()),
        ("\"word \"|\"word help \"".to_owned(), all(false).join(" ")),
        ("\"flag \"".to_owned(), all(true).join(" ") + " --help"),
    ];
    for group in all(false) {
        let of_group: Vec<&str> = (COMMANDS.iter().filter(|c| c.group() == group))
            .filter_map(Command::in_group)
            .collect();
        if !of_group.is_empty() {
            let at = format!("\"word {group} \"|\"word help {group} \"");
            cases.push((at, of_group.join(" ")));
        }
    }
    for command in COMMANDS {
        let flags: String = (command.all_flags())
            .map(|flag| format!("--{} ", flag.name))
            .collect();
        cases.push((format!("\"flag {} \"*", command.name), flags + "--help"));
    }
    let cases: String = (cases.iter())
        .map(|(at, found)| format!("    {at}) _drydock_found=\"{found}\" ;;\n"))
        .collect();
    format!(
        "_drydock_words() {{\n  \
           _drydock_found=\n  \
           case \"$2\" in -*) set -- \"flag $1\" ;; *) set -- \"word $1\" ;; esac\n  \
           case \"$1\" in\n{cases}  esac\n}}"
    )
}
