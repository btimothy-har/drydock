//! The Tailscale version a server is moved to: the one `recipe/server/pins.json` names on the
//! repository's main, taken only when it is well formed and at least 5 days old, else the one this
//! program carries, with the reason.

use drydock_core::types::TailscaleVersion;
use serde_json::Value;

use crate::recipe;

/// Where main's pins are, from the repository's root.
pub(crate) const PINS: &str = "recipe/server/pins.json";
const CARRIED: &str = "pins.json";
const NAME: &str = "tailscale_package";

const DAY: u64 = 86_400;
const HOLD_DAYS: u64 = 5;

/// The version, and why it is not main's when it is not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TailscalePin {
    pub(crate) version: TailscaleVersion,
    pub(crate) note: Option<String>,
}

/// The seconds since 1970 at which the day `text` (`2026-12-04`) ends, in UTC.
fn end_of_day(text: &str) -> Option<u64> {
    let digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    let [year, month, day] = text.split('-').collect::<Vec<_>>()[..] else {
        return None;
    };
    if (year.len(), month.len(), day.len()) != (4, 2, 2)
        || ![year, month, day].map(digits)[..].iter().all(|ok| *ok)
    {
        return None;
    }
    let (year, month, day): (u64, u64, u64) =
        (year.parse().ok()?, month.parse().ok()?, day.parse().ok()?);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 => 28 + u64::from(leap),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    if year < 1970 || day == 0 || day > days {
        return None;
    }
    // A civil date to days, with years starting in March so the leap day ends one
    // (https://howardhinnant.github.io/date_algorithms.html, days_from_civil).
    let y = if month <= 2 { year - 1 } else { year };
    let yoe = y % 400;
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let since = y / 400 * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some((since + 1) * DAY)
}

// The version `pins` names, and the day it was released.
fn read(pins: &[u8]) -> Option<(TailscaleVersion, u64)> {
    let pins: Vec<Value> = serde_json::from_slice(pins).ok()?;
    let mut named = pins.iter().filter(|pin| pin["name"] == NAME);
    let (pin, None) = (named.next()?, named.next()) else {
        return None;
    };
    let version = TailscaleVersion::try_from(pin["version"].as_str()?.to_owned()).ok()?;
    Some((version, end_of_day(pin["released"].as_str()?)?))
}

/// Main's pin out of `main`, the file as it was read there, when it is one to take at `now`.
pub(crate) fn choose(main: Option<Vec<u8>>, now: u64) -> TailscalePin {
    let why = match main.as_deref().map(read) {
        None => "main could not be reached",
        Some(None) => "main's pin was refused (it names no version with its release date)",
        Some(Some((_, released))) if now < released + HOLD_DAYS * DAY => {
            "main's pin was refused (it is under 5 days old)"
        }
        Some(Some((version, _))) => {
            return TailscalePin {
                version,
                note: None,
            };
        }
    };
    let (_, carried) = (recipe::files().iter())
        .find(|(name, _)| *name == CARRIED)
        .expect("the recipe has its pins");
    let (version, _) = read(carried).expect("recipe/check-pins.sh checks the carried pins");
    TailscalePin {
        version,
        note: Some(format!("{why}: the one this drydock carries")),
    }
}
