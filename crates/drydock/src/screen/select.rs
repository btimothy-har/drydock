//! The mark on the Cloud tab's rows, in the order drawn: the servers section (each server and then
//! its apps, or one row saying there are none), the volumes section (each volume, or one row saying
//! there are none), then the Cloudflare row. A section's rows are its variants of `Selected`; an
//! empty section keeps one row, so its keys stay reachable. The mark is kept as the row last
//! marked and its position, and read against the rows Home holds now, so a reload by any means
//! leaves it on the same row when that row is still there, else at the same position, or on the
//! last row when there are fewer. Before any movement it holds only the position 0.

use drydock_core::types::{AppName, ServerName, VolumeName};

use super::{Home, Page, Screen, Tab};

/// What the mark is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selected {
    Server(ServerName),
    App(ServerName, AppName),
    /// The servers section, which holds none.
    NoServer,
    Volume(VolumeName),
    /// The volumes section, which holds none.
    NoVolume,
    Cloudflare,
}

#[derive(Debug, Default)]
pub(super) struct Mark {
    at: Option<Selected>,
    position: usize,
}

impl Home {
    // Never empty. A name that is no valid name makes no row; none from the store is.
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
        if self.servers.is_empty() {
            rows.push(Selected::NoServer);
        }
        rows.extend(
            (self.volumes.iter())
                .filter_map(|volume| VolumeName::try_from(volume.name.clone()).ok())
                .map(Selected::Volume),
        );
        if self.volumes.is_empty() {
            rows.push(Selected::NoVolume);
        }
        rows.push(Selected::Cloudflare);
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
    /// The row the mark is on, when the Cloud tab shows Home's list (no page of a server
    /// or an app over it).
    pub fn selected(&self) -> Option<Selected> {
        let list = matches!(self.page, Page::Home) && self.tab == Tab::Cloud;
        (list && self.opened.is_none() && self.opened_app.is_none()).then(|| self.marked())
    }

    // The row the mark is on among Home's rows, whatever is shown.
    pub(super) fn marked(&self) -> Selected {
        let rows = self.home.selectable();
        rows[self.mark.index(&rows)].clone()
    }

    pub(super) fn move_mark(&mut self, down: bool) {
        let rows = self.home.selectable();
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

    /// Keeps the mark on the row it is on by its name, so a reload leaves it there.
    pub(super) fn hold_mark(&mut self) {
        let rows = self.home.selectable();
        let at = self.mark.index(&rows);
        self.mark = Mark {
            at: Some(rows[at].clone()),
            position: at,
        };
    }
}
