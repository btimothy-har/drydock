//! The pick list of a form's Region or Size: the form kept behind it, the read of Vultr's list
//! waited for, then the rows to choose from.

use crossterm::event::KeyCode;
use drydock_core::error::Result;

use crate::vendor::Listed;

use super::Wanted;
use super::form::{self, Form};
use super::new_server::NewServer;

/// The rows once read, and the one the cursor is on.
pub struct Shown {
    pub rows: Vec<Listed>,
    pub cursor: usize,
}

/// The form a list was opened from.
pub enum Behind {
    New(NewServer),
    First(Form),
}

pub struct Pick {
    pub form: Behind,
    pub wanted: Wanted,
    /// `None` while the read is waited for.
    pub shown: Option<Shown>,
}

impl Pick {
    pub fn new(form: Behind, wanted: Wanted) -> Pick {
        Pick {
            form,
            wanted,
            shown: None,
        }
    }

    // The field of the form the list was opened from.
    pub fn field(&self) -> usize {
        match self.wanted {
            Wanted::Regions { .. } => 1,
            Wanted::FirstRegions { .. } => form::REGION,
            Wanted::Sizes { .. } => 2,
        }
    }

    /// The field's text in the form behind the list.
    pub fn value(&self) -> &str {
        match &self.form {
            Behind::New(form) => &form.values[self.field()],
            Behind::First(form) => &form.values[self.field()],
        }
    }

    /// What the settings default the field to; the first start makes them, so it has none.
    pub fn default_of(&self) -> Option<String> {
        match &self.form {
            Behind::New(form) => form.default_of(self.field()),
            Behind::First(_) => None,
        }
    }

    /// What the list is of, as the pages say it.
    pub fn what(&self) -> String {
        match &self.wanted {
            Wanted::Regions { .. } | Wanted::FirstRegions { .. } => "regions".to_owned(),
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
                Wanted::Regions { .. } | Wanted::FirstRegions { .. } => {
                    "Vultr lists no region".to_owned()
                }
                Wanted::Sizes { region } => format!("Vultr lists no size in region {region}"),
            });
        }
        if let (Wanted::Regions { .. }, Behind::New(form)) = (&self.wanted, &mut self.form) {
            form.heard(&rows);
        }
        let cursor = rows
            .iter()
            .position(|row| row.id == self.value())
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
                let id = shown.rows[shown.cursor].id.clone();
                match &mut self.form {
                    Behind::New(form) => {
                        form.values[field] = id;
                        form.edited[field] = true;
                    }
                    Behind::First(form) => form.values[field] = id,
                }
                return true;
            }
            _ => {}
        }
        false
    }
}
