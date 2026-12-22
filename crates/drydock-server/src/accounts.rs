//! The accounts of the server, read from the password and group files, and the numbers an app's
//! account has. Read instead of asked (`getent`, `id`) so what a run sees is one file, and a
//! test supplies it.

use std::fs;
use std::path::Path;

use drydock_core::error::{Error, Result};
use drydock_core::files;
use drydock_core::paths::{APP_UID_BASE, APP_USER_PREFIX};
use drydock_core::types::{AppName, Uid};

/// The highest id an app may have; the lowest is `APP_UID_BASE`.
pub const APP_UID_MAX: u32 = 59999;

/// The first sub-id of uid `APP_UID_BASE`: uid n has the block of `SUB_ID_COUNT` ids that
/// starts `(n - APP_UID_BASE) * SUB_ID_COUNT` above it.
const SUB_ID_BASE: u32 = 200_000_000;
const SUB_ID_COUNT: u32 = 65_536;

/// FNV-1a, 64 bit, then MurmurHash3's 64-bit finalizer (fmix64). Written out because the
/// standard library's hasher is not promised to stay the same across versions, and an app's
/// number must never change. The finalizer spreads the last byte, which FNV-1a alone moves
/// the high bits by too little: without it `web0` to `web9` would share one number.
fn name_hash(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash ^= hash >> 33;
    hash = hash.wrapping_mul(0xff51_afd7_ed55_8ccd);
    hash ^= hash >> 33;
    hash = hash.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    hash ^ (hash >> 33)
}

/// The uid of an app, from its name alone, so the app has the same number on every server and
/// the files it wrote on a volume are its own wherever the volume goes. Changing this gives
/// every app a new number. The high bits of the hash pick the number, not a remainder.
pub fn app_uid(app: &AppName) -> Uid {
    let span = u128::from(APP_UID_MAX - APP_UID_BASE + 1);
    let offset = (u128::from(name_hash(app.as_str().as_bytes())) * span) >> 64;
    Uid::try_from(APP_UID_BASE + offset as u32).expect("the offset is below the span")
}

/// The sub-ids of the app with this uid, first and last, as `usermod` takes them: one block
/// per uid, so no two apps share one.
pub fn sub_range(uid: Uid) -> (u64, u64) {
    let first =
        u64::from(SUB_ID_BASE) + u64::from(u32::from(uid) - APP_UID_BASE) * u64::from(SUB_ID_COUNT);
    (first, first + u64::from(SUB_ID_COUNT - 1))
}

/// Names, their numbers and, in the password file, their primary group, from a file in the
/// form of the password or group file.
pub struct Accounts(Vec<(String, u32, Option<u32>)>);

impl Accounts {
    pub fn load(path: &Path) -> Result<Accounts> {
        let text = fs::read_to_string(path)
            .map_err(|e| Error::failure(format!("cannot read {}: {e}", path.display())))?;
        let accounts = text
            .lines()
            .filter_map(|line| {
                let mut fields = line.split(':');
                let name = fields.next()?;
                let id = fields.nth(1)?.parse().ok()?;
                let gid = fields.next().and_then(|g| g.parse().ok());
                Some((name.to_owned(), id, gid))
            })
            .collect();
        Ok(Accounts(accounts))
    }

    pub fn uid_of(&self, name: &str) -> Option<u32> {
        self.0
            .iter()
            .find(|(n, ..)| n == name)
            .map(|(_, id, _)| *id)
    }

    /// The primary group of an account of the password file.
    pub fn gid_of(&self, name: &str) -> Option<u32> {
        self.0
            .iter()
            .find(|(n, ..)| n == name)
            .and_then(|(.., gid)| *gid)
    }

    /// A name other than `except` with this number.
    pub fn holder_of(&self, id: u32, except: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(n, i, _)| *i == id && n != except)
            .map(|(n, ..)| n.as_str())
    }

    /// What follows `app-` in the name of each app account, in name order.
    pub fn app_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self
            .0
            .iter()
            .filter_map(|(name, ..)| name.strip_prefix(APP_USER_PREFIX))
            .collect();
        names.sort_unstable();
        names
    }
}

/// The ranges of `/etc/subuid` or `/etc/subgid`: owner, first and last id. A missing file has
/// none. Read as wide as shadow reads them, so a range past 2^32 still counts as an overlap.
pub struct SubIds(Vec<(String, u64, u64)>);

impl SubIds {
    pub fn load(path: &Path) -> Result<SubIds> {
        let text = files::read_optional(path)?.unwrap_or_default();
        let ranges = text
            .lines()
            .filter_map(|line| {
                let mut fields = line.split(':');
                let owner = fields.next()?;
                let first: u64 = fields.next()?.parse().ok()?;
                let count: u64 = fields.next()?.parse().ok()?;
                let last = first.checked_add(count.checked_sub(1)?)?;
                Some((owner.to_owned(), first, last))
            })
            .collect();
        Ok(SubIds(ranges))
    }

    pub fn ranges_of(&self, owner: &str) -> Vec<(u64, u64)> {
        self.0
            .iter()
            .filter(|(o, _, _)| o == owner)
            .map(|(_, first, last)| (*first, *last))
            .collect()
    }

    /// An owner other than those `ignore` names whose range shares an id with `first..=last`.
    pub fn overlapping(
        &self,
        (first, last): (u64, u64),
        ignore: impl Fn(&str) -> bool,
    ) -> Option<&str> {
        self.0
            .iter()
            .find(|(o, f, l)| !ignore(o) && *f <= last && first <= *l)
            .map(|(o, _, _)| o.as_str())
    }
}
