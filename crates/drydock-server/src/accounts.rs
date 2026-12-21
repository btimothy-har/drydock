//! The accounts of the server, read from the password file. Read instead of asked
//! (`getent`, `id`) so what a run sees is one file, and a test supplies it.

use std::fs;
use std::path::Path;

use drydock_core::error::{Error, Result};
use drydock_core::paths::{APP_UID_BASE, APP_USER_PREFIX};

/// The highest id an app may have; the lowest is `APP_UID_BASE`.
pub const APP_UID_MAX: u32 = 59999;

pub struct Accounts(Vec<(String, u32)>);

impl Accounts {
    pub fn load(passwd: &Path) -> Result<Accounts> {
        let text = fs::read_to_string(passwd)
            .map_err(|e| Error::failure(format!("cannot read {}: {e}", passwd.display())))?;
        let accounts = text
            .lines()
            .filter_map(|line| {
                let mut fields = line.split(':');
                let name = fields.next()?;
                let uid = fields.nth(1)?.parse().ok()?;
                Some((name.to_owned(), uid))
            })
            .collect();
        Ok(Accounts(accounts))
    }

    pub fn uid_of(&self, name: &str) -> Option<u32> {
        self.0.iter().find(|(n, _)| n == name).map(|(_, uid)| *uid)
    }

    pub fn holder_of(&self, uid: u32) -> Option<&str> {
        self.0
            .iter()
            .find(|(_, u)| *u == uid)
            .map(|(n, _)| n.as_str())
    }

    /// The ids in the app range, whoever holds them.
    pub fn app_range_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.0
            .iter()
            .map(|(_, uid)| *uid)
            .filter(|uid| (APP_UID_BASE..=APP_UID_MAX).contains(uid))
    }

    /// What follows `app-` in the name of each app account, in name order.
    pub fn app_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self
            .0
            .iter()
            .filter_map(|(name, _)| name.strip_prefix(APP_USER_PREFIX))
            .collect();
        names.sort_unstable();
        names
    }
}
