//! The mark on Home's rows: the server rows and app rows in the order drawn, a server and then
//! its apps. The mark is kept as the row last marked and its position, and read against the rows
//! Home holds now, so a reload by any means leaves it on the same row when that row is still there,
//! else at the same position, or on the last row when there are fewer. Before any movement it
//! holds only the position 0.

use drydock_core::types::{AppName, ServerName};

use super::{Home, Page, Screen};

/// What the mark is on: a server, or an app of a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selected {
    Server(ServerName),
    App(ServerName, AppName),
}

impl Selected {
    pub fn server(&self) -> &ServerName {
        match self {
            Selected::Server(server) | Selected::App(server, _) => server,
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct Mark {
    at: Option<Selected>,
    position: usize,
}

impl Home {
    // A name that is no valid name makes no row; none from the store is.
    fn selectable(&self) -> Vec<Selected> {
        let mut rows = Vec::new();
        for server in &self.servers {
            let Ok(name) = ServerName::try_from(server.name.clone()) else {
                continue;
            };
            rows.push(Selected::Server(name.clone()));
            for app in &server.apps {
                if let Ok(app) = AppName::try_from(app.name.clone()) {
                    rows.push(Selected::App(name.clone(), app));
                }
            }
        }
        rows
    }
}

impl Mark {
    // `rows` is not empty.
    fn index(&self, rows: &[Selected]) -> usize {
        self.at
            .as_ref()
            .and_then(|at| rows.iter().position(|row| row == at))
            .unwrap_or(self.position.min(rows.len() - 1))
    }
}

impl Screen {
    /// The row the mark is on, when Home is shown and has rows.
    pub fn selected(&self) -> Option<Selected> {
        let rows = self.home.selectable();
        (matches!(self.page, Page::Home) && !rows.is_empty())
            .then(|| rows[self.mark.index(&rows)].clone())
    }

    pub(super) fn move_mark(&mut self, down: bool) {
        let rows = self.home.selectable();
        if rows.is_empty() {
            return;
        }
        let from = self.mark.index(&rows);
        let to = if down {
            (from + 1).min(rows.len() - 1)
        } else {
            from.saturating_sub(1)
        };
        self.mark = Mark {
            at: Some(rows[to].clone()),
            position: to,
        };
    }
}
