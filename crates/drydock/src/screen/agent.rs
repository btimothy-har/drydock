//! The page that offers to add the vault drydock to 1Password's SSH agent file, once a session.

use drydock_core::error::Error;

use crate::agent_file::Change;

use super::Home;
use super::draw::{broken, rule, wrapped};
use super::draw_plan_run::{LEAD, TARGET_WIDTH, indented};

/// Where the file is, as the page and the notes say it.
const SHOWN: &str = "~/.config/1Password/ssh/agent.toml";
const PERSONAL: &str = "A personal vault not named Private needs its own [[ssh-keys]] entry.";

pub struct Agent {
    pub change: Change,
}

impl Agent {
    pub const BAR: &'static str = "y do it   n not now   ? help";

    pub fn header(&self) -> String {
        super::draw::right_aligned(" drydock ─ 1Password's SSH agent ─ plan", "1 step")
    }

    pub fn rows(&self) -> Vec<String> {
        let target = format!(
            "1Password's SSH agent file {SHOWN}: add vault {} to the keys it offers",
            self.change.vault
        );
        let mut target = wrapped(&broken(&target, TARGET_WIDTH), TARGET_WIDTH).into_iter();
        let mut rows = vec![rule()];
        rows.push(format!(
            "  {:<4}{:<11}{:<9}{}",
            "1.",
            "mac",
            "write",
            target.next().unwrap_or_default()
        ));
        rows.extend(target.map(|row| format!("{}{row}", " ".repeat(LEAD))));
        rows.push(String::new());
        let vault = &self.change.vault;
        let (heading, undo) = if self.change.creates {
            (
                "The file is made with:",
                format!(
                    "Undo: delete the file, or remove the [[ssh-keys]] entry with vault = \"{vault}\""
                ),
            )
        } else {
            (
                "These lines are added at the end of the file:",
                format!(
                    "Undo: remove the [[ssh-keys]] entry with vault = \"{vault}\" from the file"
                ),
            )
        };
        rows.push(format!("  {heading}"));
        rows.extend(self.change.text.lines().map(|line| match line {
            "" => String::new(),
            line => format!("    {line}"),
        }));
        rows.push(String::new());
        rows.extend(indented(&undo));
        rows.push(String::new());
        rows.extend(indented(PERSONAL));
        rows
    }

    pub fn help_rows() -> Vec<String> {
        let mut rows = vec![rule(), "  Keys on this page".to_owned(), String::new()];
        rows.extend(
            [
                ("y", "write the file as shown, then go to Cloud"),
                ("n or Esc", "go to Cloud and leave the file as it is"),
                ("?", "this page; any key closes it"),
            ]
            .map(|(key, what)| format!("  {key:<13}{what}")),
        );
        rows.push(String::new());
        rows.extend(indented("Nothing is written before the y."));
        rows
    }

    /// Writes the file, and says on the Cloud tab how it went.
    pub fn write(&self, home: &mut Home) {
        let note = match self.change.write() {
            Ok(()) => format!("wrote {SHOWN}"),
            Err(error) => format!("could not write {SHOWN}: {}", error.message),
        };
        add_note(home, note);
    }
}

/// Says on the Cloud tab that the file could not be read.
pub fn unreadable(home: &mut Home, error: Error) {
    add_note(home, format!("could not read {SHOWN}: {}", error.message));
}

// Beside the note Home has, which may be a warning about the record.
fn add_note(home: &mut Home, note: String) {
    home.note = Some(match home.note.take() {
        Some(old) => format!("{old}; {note}"),
        None => note,
    });
}
