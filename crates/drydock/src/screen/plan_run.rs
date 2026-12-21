//! The plan a server action shows.

use crossterm::event::KeyCode;

use crate::engine::Action;
use crate::engine::plan::Plan;

use super::Page;
use super::draw::clipped;
use super::draw_plan_run::review_body;
use super::new_server::NewServer;
use super::scroll::Scroll;

/// What the page that asked for an action keeps, to go back to when the plan cannot be made and
/// to plan again from.
pub enum Kept {
    New(NewServer),
}

// Only so a page can be taken apart where it stands.
impl Default for Kept {
    fn default() -> Kept {
        Kept::New(NewServer::default())
    }
}

// The widest the words after `drydock ─` may be: the header also holds `─ not started` or, at the
// right edge, `10 steps`, and the whole must fit 80 columns.
const HEADING_WIDTH: usize = 55;

/// What the header calls the action: `drydock ─ <this> ─ plan`.
pub fn heading(action: &Action) -> String {
    let words = match action {
        Action::New { name, .. } => format!("new server \"{name}\""),
        Action::AddApp { server, app, .. } => format!("add \"{app}\" to \"{server}\""),
        Action::Destroy { name } => format!("destroy \"{name}\""),
    };
    clipped(&words, HEADING_WIDTH)
}

impl Kept {
    /// The page the plan could not be made from, saying why: the form.
    pub fn back(self, why: String) -> Page {
        let Kept::New(mut form) = self;
        form.error = Some(why);
        Page::New(form)
    }
}

/// What the page after the form holds: what the form kept, the action, and, once the engine has
/// answered, the plan.
pub struct Review {
    pub kept: Kept,
    pub action: Action,
    pub shown: Option<Shown>,
    scroll: Scroll,
}

impl Review {
    pub fn new(kept: Kept, action: Action) -> Review {
        Review {
            kept,
            action,
            shown: None,
            scroll: Scroll::default(),
        }
    }

    /// Moves the plan's rows when the key is one that does; false for any other.
    pub fn scrolled(&mut self, code: KeyCode, letter: Option<char>) -> bool {
        let total = review_body(self).len();
        self.scroll.key(code, letter, total)
    }

    /// The rows of the plan that show.
    pub fn window(&self, rows: Vec<String>) -> Vec<String> {
        self.scroll.window(rows)
    }
}

pub struct Shown {
    pub plan: Plan,
}
