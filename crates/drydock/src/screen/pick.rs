//! The pick list of the new-server form: the form kept behind it, the read of Vultr's list waited
//! for, then the rows to choose from.

use crossterm::event::KeyCode;
use drydock_core::error::Result;

use crate::vendor::Listed;

use super::Wanted;
use super::new_server::NewServer;

/// The rows once read, and the one the cursor is on.
pub struct Shown {
    pub rows: Vec<Listed>,
    pub cursor: usize,
}

pub struct Pick {
    pub form: NewServer,
    pub wanted: Wanted,
    /// `None` while the read is waited for.
    pub shown: Option<Shown>,
}

impl Pick {
    pub fn new(form: NewServer, wanted: Wanted) -> Pick {
        Pick {
            form,
            wanted,
            shown: None,
        }
    }

    // The field of the form the list was opened from.
    pub fn field(&self) -> usize {
        match self.wanted {
            Wanted::Regions => 1,
            Wanted::Sizes { .. } => 2,
        }
    }

    /// What the list is of, as the pages say it.
    pub fn what(&self) -> String {
        match &self.wanted {
            Wanted::Regions => "regions".to_owned(),
            Wanted::Sizes { region } => format!("sizes in region {region}"),
        }
    }

    /// Whether an answer for `wanted` is the one this page is waiting for.
    pub fn waits_for(&self, wanted: &Wanted) -> bool {
        self.shown.is_none() && self.wanted == *wanted
    }

    /// Shows what was read, with the cursor on the field's text; the sentence for the form when
    /// there is nothing to show.
    pub fn show(&mut self, listed: Result<Vec<Listed>>) -> std::result::Result<(), String> {
        let rows = listed.map_err(|error| error.message)?;
        if rows.is_empty() {
            return Err(match &self.wanted {
                Wanted::Regions => "Vultr lists no region".to_owned(),
                Wanted::Sizes { region } => format!("Vultr lists no size in region {region}"),
            });
        }
        let cursor = rows
            .iter()
            .position(|row| row.id == self.form.values[self.field()])
            .unwrap_or(0);
        self.shown = Some(Shown { rows, cursor });
        Ok(())
    }

    /// Whether the list is left: by Esc, or by Enter on a row, which is put in the field.
    pub fn key(&mut self, code: KeyCode) -> bool {
        let field = self.field();
        match (code, &mut self.shown) {
            (KeyCode::Esc, _) => return true,
            (KeyCode::Up, Some(shown)) => shown.cursor = shown.cursor.saturating_sub(1),
            (KeyCode::Down, Some(shown)) => {
                shown.cursor = (shown.cursor + 1).min(shown.rows.len() - 1);
            }
            (KeyCode::Enter, Some(shown)) => {
                self.form.values[field] = shown.rows[shown.cursor].id.clone();
                self.form.edited[field] = true;
                return true;
            }
            _ => {}
        }
        false
    }
}
