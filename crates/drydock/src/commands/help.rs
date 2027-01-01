//! What drydock says of its commands: the list of them, the help of one, the usage in an error,
//! and the part of `docs/commands.md` that describes them. All of it is made from `COMMANDS`, and
//! nothing is read or started for it.

use drydock_core::error::{Error, Result};

use super::describe::{COMMANDS, Command, Flag, Page};

const WIDTH: usize = 80;
const REPOSITORY: &str = "https://github.com/btimothy-har/drydock";

/// What a command line names.
pub(super) enum Named<'a> {
    Command(&'a Command),
    /// The first word of several commands, with none of theirs after it.
    Group(&'a Command),
    /// No command: the words that should name one, and the group when the first word is one.
    Unknown(String, Option<&'a Command>),
}

/// Whether the line asks for help, wherever it does. Nothing of the line is then run.
pub fn is_asked(args: &[String]) -> bool {
    args.iter().any(|arg| is_flag(arg))
}

fn is_flag(arg: &str) -> bool {
    matches!(arg, "--help" | "-h")
}

/// The command that `word` and the words after it name.
pub(super) fn named<'a>(asked: &str, rest: &[String]) -> Named<'a> {
    let group: Vec<&Command> = COMMANDS.iter().filter(|c| c.is_named(asked)).collect();
    let Some(first) = group.first() else {
        return Named::Unknown(asked.to_owned(), None);
    };
    if first.in_group().is_none() {
        return Named::Command(first);
    }
    let in_group = |word: &str| group.iter().find(|c| c.in_group() == Some(word));
    let flag =
        |name: &str| (group.iter().flat_map(|c| c.all_flags())).find(|flag| flag.name == name);
    let mut words = rest.iter();
    // After a flag the group doesn't have, a word may be its value: the parser refuses the flag.
    let mut unknown_flag = false;
    while let Some(word) = words.next() {
        if let Some(name) = word.strip_prefix("--") {
            match flag(name) {
                Some(flag) if flag.value.is_some() => drop(words.next()),
                Some(_) => {}
                None => unknown_flag |= !name.is_empty(),
            }
        } else if let Some(command) = in_group(word) {
            return Named::Command(command);
        } else if !word.starts_with('-') && !unknown_flag {
            return Named::Unknown(format!("{asked} {word}"), Some(first));
        }
    }
    Named::Group(first)
}

/// The help that a line asks for, `help` itself left out of it.
pub fn text(args: &[String]) -> Result<String> {
    let mut words: Vec<String> = (args.iter().filter(|arg| !is_flag(arg))).cloned().collect();
    // A flag before the command names nothing.
    let starts =
        |word: &String| !word.starts_with('-') || matches!(named(word, &[]), Named::Command(_));
    words.drain(..words.iter().position(starts).unwrap_or(words.len()));
    // `help help` is the help of `help`, and `help` before another command is only the asking.
    if words.len() > 1 && words[0] == "help" {
        words.remove(0);
    }
    let Some((word, rest)) = words.split_first() else {
        return Ok(every_command());
    };
    match named(word, rest) {
        Named::Command(command) => Ok(of_command(command)),
        Named::Group(first) => Ok(of_group(first.group())),
        Named::Unknown(words, group) => Err(unknown(&words, group)),
    }
}

fn manual(path: &str) -> String {
    // A release has the tag of its version; a build from a clone may have none yet.
    let at = match crate::server_tree::release() {
        Some(_) => concat!("v", env!("CARGO_PKG_VERSION")),
        None => "main",
    };
    let file = path.split('#').next().unwrap_or(path);
    format!("Manual: {REPOSITORY}/blob/{at}/docs/{file}")
}

// `words` in lines that fit the width, after `lead`, which the further lines are set under.
fn filled<'a>(lead: &str, words: impl IntoIterator<Item = &'a str>) -> String {
    let hang = lead.chars().count();
    let mut lines = vec![lead.to_owned()];
    let mut blank = true;
    for word in words {
        let line = lines.last_mut().expect("there is a line");
        let space = usize::from(!blank);
        if !blank && line.chars().count() + space + word.chars().count() > WIDTH {
            lines.push(format!("{}{word}", " ".repeat(hang)));
        } else {
            line.push_str(&" ".repeat(space));
            line.push_str(word);
        }
        blank = false;
    }
    lines.join("\n")
}

// A usage line cut at its spaces, but for those inside brackets.
fn parts(usage: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut start, mut depth) = (0, 0);
    for (at, c) in usage.char_indices() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth -= 1,
            // A flag and its value stay together.
            ' ' if depth == 0
                && !(usage[start..at].starts_with("--") && usage[at..].starts_with(" <")) =>
            {
                parts.push(&usage[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&usage[start..]);
    parts
}

// A text of the description as a terminal shows it.
fn bare(text: &str) -> String {
    text.replace('`', "")
}

fn usage_in_help(line: &str) -> String {
    // What follows the first line stands further in than `filled` would set it.
    filled("      ", parts(line)).replacen("      ", "  ", 1)
}

fn rows(rows: &[(String, String)]) -> String {
    let width = rows.iter().map(|(name, _)| name.chars().count()).max();
    let width = width.unwrap_or(0) + 2;
    let row = |(name, what): &(String, String)| {
        filled(&format!("  {name:<width$}"), what.split_whitespace())
    };
    rows.iter().map(row).collect::<Vec<_>>().join("\n")
}

fn every_command() -> String {
    let all: Vec<(String, String)> = (COMMANDS.iter())
        .map(|c| (c.name.to_owned(), c.line.to_owned()))
        .collect();
    let listed = rows(&all);
    // A blank line where a group begins or ends.
    let mut shown = String::new();
    let mut before: Option<&Command> = None;
    for (command, row) in COMMANDS.iter().zip(listed.split("\n")) {
        let grouped = |c: &Command| c.in_group().map(|_| c.group());
        if before.is_some_and(|before| grouped(before) != grouped(command)) {
            shown.push('\n');
        }
        shown.push_str(row);
        shown.push('\n');
        before = Some(command);
    }
    format!(
        "drydock: your own cloud, private by default\n\n\
         Usage:\n  \
           drydock                      opens the screen\n  \
           drydock <command> [flags]    runs one command\n\n\
         Commands:\n{shown}\n\
         drydock help <command> shows a command's flags and an example.\n\
         {}\n\n{}",
        filled(
            "",
            "A command that changes servers, apps, volumes or tools shows its plan, then asks before it does anything."
                .split(' ')
        ),
        manual("SUMMARY.md")
    )
}

fn of_group(group: &str) -> String {
    let all: Vec<(String, String)> = (COMMANDS.iter().filter(|c| c.group() == group))
        .map(|c| (c.name.to_owned(), c.line.to_owned()))
        .collect();
    format!(
        "Commands of drydock {group}:\n{}\n\n\
         drydock help {} shows the flags of that one and an example.\n\n{}",
        rows(&all),
        all[0].0,
        manual("commands.md")
    )
}

fn of_command(command: &Command) -> String {
    let usage: Vec<String> = (command.usage_lines().iter())
        .map(|line| usage_in_help(line))
        .collect();
    let mut said = vec![
        filled(
            "",
            format!("drydock {}: {}", command.name, command.line).split(' '),
        ),
        format!("Usage:\n{}", usage.join("\n")),
    ];
    if !command.more.is_empty() {
        said.push(filled("", bare(command.more).split(' ')));
    }
    let flags: Vec<(String, String)> = (command.all_flags())
        .map(|flag| (flag.shown(), bare(flag.what)))
        .collect();
    if !flags.is_empty() {
        said.push(format!("Flags:\n{}", rows(&flags)));
    }
    said.push(format!("Example:\n  {}", command.example));
    said.push(manual(command.page.path));
    said.join("\n\n")
}

/// The usage of the command that `args`, the words after `group`, name, or of all of the group
/// when they name none.
pub fn usage(group: &str, args: &[String]) -> Error {
    let lines: Vec<String> = match named(group, args) {
        Named::Command(command) => command.usage_lines(),
        _ => (COMMANDS.iter().filter(|c| c.is_named(group)))
            .flat_map(Command::usage_lines)
            .collect(),
    };
    Error::usage(format!("usage: {}", lines.join("\n       ")))
}

/// The line under what is wrong with a command line, which says where to read more.
pub(super) fn pointer(named: &Named) -> String {
    match named {
        Named::Command(command) => format!("drydock {} --help says more.", command.name),
        Named::Group(first) => lists(first),
        Named::Unknown(..) => "drydock help lists every command.".to_owned(),
    }
}

fn lists(group: &Command) -> String {
    format!("drydock help {} lists its commands.", group.group())
}

/// That `words` are no command, with the nearest one, and where the commands are listed.
pub(super) fn unknown(words: &str, group: Option<&Command>) -> Error {
    let typed = words.rsplit(' ').next().unwrap_or(words);
    let words_of = |c: &Command| match group {
        Some(_) => [c.in_group(), None],
        None => [Some(c.group()), c.also],
    };
    let near = (COMMANDS.iter())
        .filter(|c| group.is_none_or(|group| c.group() == group.group()))
        .flat_map(|c| words_of(c).into_iter().flatten().map(move |word| (word, c)))
        .map(|(word, c)| (distance(typed, word), c))
        .min_by_key(|(distance, _)| *distance)
        .filter(|(distance, _)| *distance <= (typed.chars().count() / 3).max(1))
        .map(|(_, command)| command);
    let hint = near.map(|near| {
        let name = if group.is_some() {
            near.name
        } else {
            near.group()
        };
        format!(" Did you mean \"{name}\"?")
    });
    let more = match (group, near) {
        (Some(group), _) => lists(group),
        // A group alone is no command either.
        (None, Some(near)) if near.in_group().is_some() => lists(near),
        _ => "drydock help lists every command.".to_owned(),
    };
    Error::usage(format!(
        "unknown command \"{words}\"{}\n{more}",
        hint.map_or(String::new(), |hint| format!(".{hint}"))
    ))
}

// How many letters have to be put in, taken out, replaced or swapped with the next to make one
// word of the other. The dashes before a word don't count.
fn distance(a: &str, b: &str) -> usize {
    let letters = |word: &str| word.trim_start_matches('-').chars().collect::<Vec<char>>();
    let (a, b) = (letters(a), letters(b));
    let mut rows = vec![(0..=b.len()).collect::<Vec<usize>>()];
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let replaced = rows[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
            let mut least = replaced.min(rows[i - 1][j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                least = least.min(rows[i - 2][j - 2] + 1);
            }
            row.push(least);
        }
        rows.push(row);
    }
    rows[a.len()][b.len()]
}

/// The table of a manual's page for `flags`.
pub fn flag_table<'a>(flags: impl IntoIterator<Item = &'a Flag>) -> String {
    let rows = (flags.into_iter()).map(|flag| {
        // A bar would end the cell.
        let shown = flag.shown().replace('|', "\\|");
        format!("| `{shown}` | {} |\n", flag.what)
    });
    format!(
        "| Flag | What it does |\n|---|---|\n{}",
        rows.collect::<String>()
    )
}

/// The part of `docs/commands.md` that describes each command. The flags that go with a plan are
/// in the page's own table, and not repeated.
pub fn reference() -> String {
    let section = |command: &Command| {
        let Page { title, path } = &command.page;
        // mdBook makes one dash of two that are not code.
        let heading = match command.name.starts_with('-') {
            true => format!("`{}`", command.name),
            false => command.name.to_owned(),
        };
        let mut said = format!(
            "## {heading}\n\n{}. See [{}]({path}).\n\n```sh\n{}\n```\n",
            command.line,
            title.to_lowercase(),
            command.usage_lines().join("\n")
        );
        if !command.more.is_empty() {
            said += &format!("\n{}\n", command.more);
        }
        if !command.flags.is_empty() {
            said += &format!("\n{}", flag_table(command.flags));
        }
        said
    };
    COMMANDS.iter().map(section).collect::<Vec<_>>().join("\n")
}
