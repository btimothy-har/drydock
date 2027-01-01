//! The rows of a page that are more than the screen holds: which of them show, and whether the
//! last one has been on screen.

use crossterm::event::KeyCode;

/// The rows between the rule under the header and the rule above the key bar.
pub const BODY: usize = 20;

#[derive(Default)]
pub struct Scroll {
    top: usize,
    reached_end: bool,
    /// A `y` came before the last row was on screen: the page says why it waited.
    waited: bool,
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
        self.top = self.top.min(total - page);
        let up = |by: usize| self.top.saturating_sub(by);
        let top = match (code, letter) {
            (KeyCode::Up, _) | (_, Some('k')) => up(1),
            (KeyCode::Down, _) | (_, Some('j')) => self.top + 1,
            (KeyCode::PageUp, _) => up(page),
            (KeyCode::PageDown, _) => self.top + page,
            _ => return false,
        };
        self.top = top.min(total - page);
        self.waited = false;
        // Only a page longer than the room has an end to reach: the 3 rows of the waiting page
        // that comes before a plan must not count as one.
        self.reached_end |= total > BODY && self.top + page == total;
        true
    }

    /// Shows the last rows, until a key moves them.
    pub fn show_end(&mut self) {
        self.top = usize::MAX;
    }

    /// Whether every row has been on screen; when not, the next draw says why `y` waited.
    pub fn seen(&mut self, total: usize) -> bool {
        let seen = total <= BODY || self.reached_end;
        self.waited = !seen;
        seen
    }

    /// The rows that show: `rows` itself when it fits, else a window of it and a last row saying
    /// how many are out of sight; `letters` is whether j and k scroll on this page.
    pub fn window(&self, rows: Vec<String>, letters: bool) -> Vec<String> {
        let keys = if letters {
            "Up/Down or j/k, PgUp/PgDn"
        } else {
            "Up/Down, PgUp/PgDn"
        };
        self.window_by(rows, keys)
    }

    /// The same, on a page that `keys` scroll.
    pub fn window_by(&self, mut rows: Vec<String>, keys: &str) -> Vec<String> {
        let total = rows.len();
        let page = shown(total);
        if page == total {
            return rows;
        }
        // A page whose rows grew fewer since the last key shows its end.
        let above = self.top.min(total - page);
        let below = total - above - page;
        let mut out: Vec<String> = rows.drain(above..above + page).collect();
        let place = match (above, below) {
            (0, below) => format!("{below} more below"),
            (above, 0) => format!("{above} more above"),
            (above, below) => format!("{above} more above, {below} more below"),
        };
        out.push(if self.waited {
            format!("  {place}: look through to the last row first")
        } else {
            format!("  {place}   {keys} scroll")
        });
        out
    }
}
