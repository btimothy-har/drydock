//! What drydock says of its commands, for every one of them: its help, and the manual's page that
//! is written from the same description.

use std::fs;
use std::path::{Path, PathBuf};

use drydock::commands::describe::{COMMANDS, PLAN_FLAGS};
use drydock::commands::help;

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

fn help_of(line: &str) -> String {
    help::text(&words(line)).unwrap()
}

fn docs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs")
}

// `page` with what stands between the two marks of `part` replaced.
fn with_part(page: &str, part: &str, text: &str) -> String {
    let (before, rest) = page.split_once(&format!("<!-- {part}: ")).unwrap();
    let (mark, rest) = rest.split_once('\n').unwrap();
    let end = format!("<!-- end of {part} -->");
    let (_, after) = rest.split_once(&end).unwrap();
    format!("{before}<!-- {part}: {mark}\n\n{text}\n{end}{after}")
}

#[test]
fn the_list_names_every_command_with_its_line_the_screen_and_the_manual() {
    let list = help_of("");

    for command in COMMANDS {
        let row = list
            .lines()
            .find(|line| line.starts_with(&format!("  {} ", command.name)));
        assert!(
            row.is_some_and(|row| row.ends_with(&format!("  {}", command.line))),
            "{}",
            command.name
        );
    }
    assert!(list.contains("  drydock                      opens the screen\n"));
    assert!(list.ends_with("/docs/SUMMARY.md"), "{list}");
}

#[test]
fn the_help_of_an_app_s_addresses_has_its_usage_flags_example_and_page() {
    let said = "\
drydock app address: Change the addresses of an app, or of one of its services

Usage:
  drydock app address <server> <app> [--private] [--public <domain>]
      [--dry-run] [--yes] [--json]
  drydock app address <server> <app> --service <service> [--port <port>]
      [--private] [--public <domain>] [--dry-run] [--yes] [--json]
  drydock app address <server> <app> --service <service> --remove
      [--dry-run] [--yes] [--json]

Name every address it is to have: one you leave out is turned off. The app keeps
running.

Flags:
  --private            Give it an address on your tailnet
  --public <domain>    Give it an address under this domain, which anyone on the
                       Internet can reach
  --service <service>  Add or change this service, and leave the app's other
                       addresses alone
  --port <port>        The port of the service. Without it, a new service gets a
                       free one
  --remove             Remove the service
  --dry-run            Show the plan and stop
  --yes                Answer the question with yes. With no terminal and no
                       --yes, nothing happens
  --json               Print the plan, then one JSON line per event. It never
                       asks, so add --yes to change anything

Example:
  drydock app address test1 web --service admin --private

Manual: https://github.com/btimothy-har/drydock/blob/main/docs/apps/addresses.md";

    assert_eq!(help_of("app address"), said);
}

#[test]
fn help_is_plain_text_that_fits_80_columns_but_for_the_manual_s_address() {
    let lines = (COMMANDS.iter().map(|c| c.name)).chain(["", "server", "app", "storage"]);
    for line in lines {
        for row in help_of(line).lines().filter(|r| !r.starts_with("Manual: ")) {
            assert!(row.chars().count() <= 80, "{line}: {row}");
            assert!(!row.contains(|c: char| c.is_control() || c == '`'), "{row}");
        }
    }
}

#[test]
fn a_usage_line_names_each_flag_that_the_help_explains_and_no_other() {
    for command in COMMANDS {
        let usage = command.usage_lines().join(" ");
        let mut typed: Vec<String> = usage
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .filter_map(|word| word.strip_prefix("--"))
            .filter(|word| *word != "version")
            .map(str::to_owned)
            .collect();
        typed.sort();
        typed.dedup();
        let mut explained: Vec<String> = (command.all_flags())
            .map(|flag| flag.name.to_owned())
            .collect();
        explained.sort();

        assert_eq!(typed, explained, "{}", command.name);
    }
}

#[test]
fn an_example_is_a_line_of_its_own_command() {
    for command in COMMANDS {
        let start = format!("drydock {}", command.name);

        assert!(command.example.starts_with(&start), "{}", command.example);
    }
}

#[test]
fn the_page_that_a_command_names_is_in_the_manual_under_its_title() {
    for command in COMMANDS {
        let (file, anchor) = match command.page.path.split_once('#') {
            Some((file, anchor)) => (file, Some(anchor)),
            None => (command.page.path, None),
        };
        let page = fs::read_to_string(docs().join(file)).expect(file);
        let mark = if anchor.is_some() { "## " } else { "# " };
        let heading = (page.lines())
            .filter_map(|line| line.strip_prefix(mark))
            .find(|heading| match anchor {
                // The anchor of a heading, as GitHub and mdBook make it.
                Some(anchor) => {
                    heading.to_lowercase().replace('\'', "").replace(' ', "-") == anchor
                }
                None => heading.starts_with(command.page.title),
            });

        assert!(heading.is_some(), "{}: {}", command.name, command.page.path);
    }
}

/// With `DRYDOCK_WRITE_DOCS` set, it writes the page instead.
#[test]
fn the_manual_s_page_of_commands_is_what_the_program_says_of_them() {
    let path = docs().join("commands.md");
    let page = fs::read_to_string(&path).unwrap();
    let wanted = with_part(&page, "flags", &help::flag_table(PLAN_FLAGS));
    let wanted = with_part(&wanted, "commands", &help::reference());

    if std::env::var_os("DRYDOCK_WRITE_DOCS").is_some() {
        fs::write(&path, &wanted).unwrap();
        return;
    }
    assert!(
        page == wanted,
        "docs/commands.md differs from src/commands/describe.rs. Change the description, then \
         write the page with: DRYDOCK_WRITE_DOCS=1 cargo test --locked --test help"
    );
}
