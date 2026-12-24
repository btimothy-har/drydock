//! The Storage list of the new-server form: the form kept behind it, the choices to pick from.

use crossterm::event::KeyCode;

use super::draw::{right_aligned, rule};
use super::new_server::NewServer;

pub struct StorageList {
    pub form: NewServer,
    at: usize,
}

impl StorageList {
    pub fn new(form: NewServer) -> StorageList {
        let at = form.storage_at();
        StorageList { form, at }
    }

    pub fn header(&self) -> String {
        right_aligned(" drydock ─ storage", "new server")
    }

    pub fn bar(&self) -> &'static str {
        "Up/Down move   Enter choose   Esc back"
    }

    pub fn rows(&self) -> Vec<String> {
        let mut rows = vec![
            rule(),
            "  Enter chooses the storage; a new volume's size is typed on its row.".to_owned(),
            String::new(),
        ];
        for (i, words) in self.form.storage_choices().iter().enumerate() {
            let lead = if i == self.at { ">" } else { " " };
            rows.push(format!("{lead} {words}"));
        }
        rows
    }

    /// Whether the list is left: by Esc, or by Enter, which keeps the choice on the form.
    pub fn key(&mut self, code: KeyCode, letter: Option<char>) -> bool {
        let last = self.form.storage_choices().len() - 1;
        match (code, letter) {
            (KeyCode::Up, _) | (_, Some('k')) => self.at = self.at.saturating_sub(1),
            (KeyCode::Down, _) | (_, Some('j')) => self.at = (self.at + 1).min(last),
            (KeyCode::Esc, _) => return true,
            (KeyCode::Enter, _) => {
                self.form.choose_storage(self.at);
                return true;
            }
            _ => {}
        }
        false
    }
}
