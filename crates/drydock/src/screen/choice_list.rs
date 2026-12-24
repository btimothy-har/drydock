//! The list of a form's choice, opened by Space: the form kept behind it, the choices to pick from.

use crossterm::event::KeyCode;

use super::draw::rule;

/// A form with a row that is one choice of several.
pub trait Choice {
    fn list_header(&self) -> String;
    /// The line above the choices.
    fn list_note(&self) -> &'static str;
    /// The words of each choice the list offers, in order.
    fn choices(&self) -> Vec<String>;
    /// Where the choice as it stands is among those the list offers.
    fn choice_at(&self) -> usize;
    /// Takes the `at`th of the choices the list offers.
    fn choose(&mut self, at: usize);
}

pub struct ChoiceList<F: Choice> {
    pub form: F,
    at: usize,
}

impl<F: Choice> ChoiceList<F> {
    pub fn new(form: F) -> ChoiceList<F> {
        let at = form.choice_at();
        ChoiceList { form, at }
    }

    pub fn header(&self) -> String {
        self.form.list_header()
    }

    pub fn bar(&self) -> &'static str {
        "Up/Down move   Enter choose   Esc back"
    }

    pub fn rows(&self) -> Vec<String> {
        let mut rows = vec![
            rule(),
            format!("  {}", self.form.list_note()),
            String::new(),
        ];
        for (i, words) in self.form.choices().iter().enumerate() {
            let lead = if i == self.at { ">" } else { " " };
            rows.push(format!("{lead} {words}"));
        }
        rows
    }

    /// Whether the list is left: by Esc, or by Enter, which keeps the choice on the form.
    pub fn key(&mut self, code: KeyCode, letter: Option<char>) -> bool {
        let last = self.form.choices().len() - 1;
        match (code, letter) {
            (KeyCode::Up, _) | (_, Some('k')) => self.at = self.at.saturating_sub(1),
            (KeyCode::Down, _) | (_, Some('j')) => self.at = (self.at + 1).min(last),
            (KeyCode::Esc, _) => return true,
            (KeyCode::Enter, _) => {
                self.form.choose(self.at);
                return true;
            }
            _ => {}
        }
        false
    }
}
