//! The rows of a page that are more than the screen holds: which of them show.

use crossterm::event::KeyCode;

/// The rows between the rule under the header and the rule above the key bar.
pub const BODY: usize = 20;

#[derive(Default)]
pub struct Scroll {
    top: usize,
}

// What a page of `total` rows shows of them: all, or one less than the room, which leaves a row to
// say what is out of sight.
fn shown(total: usize) -> usize {
    if total <= BODY { total } else { BODY - 1 }
}

impl Scroll {
    /// Moves the rows for Up/Down, j/k, PgUp/PgDn; false for any other key.
    pub fn key(&mut self, code: KeyCode, letter: Option<char>, total: usize) -> bool {
        let page = shown(total);
        let up = |by: usize| self.top.saturating_sub(by);
        let top = match (code, letter) {
            (KeyCode::Up, _) | (_, Some('k')) => up(1),
            (KeyCode::Down, _) | (_, Some('j')) => self.top + 1,
            (KeyCode::PageUp, _) => up(page),
            (KeyCode::PageDown, _) => self.top + page,
            _ => return false,
        };
        self.top = top.min(total - page);
        true
    }

    /// The rows that show: `rows` itself when it fits, else a window of it and a last row saying
    /// how many are out of sight.
    pub fn window(&self, mut rows: Vec<String>) -> Vec<String> {
        let total = rows.len();
        let page = shown(total);
        if page == total {
            return rows;
        }
        let (above, below) = (self.top, total - self.top - page);
        let mut out: Vec<String> = rows.drain(above..above + page).collect();
        let place = match (above, below) {
            (0, below) => format!("{below} more below"),
            (above, 0) => format!("{above} more above"),
            (above, below) => format!("{above} more above, {below} more below"),
        };
        out.push(format!("  {place}   Up/Down or j/k, PgUp/PgDn scroll"));
        out
    }
}
