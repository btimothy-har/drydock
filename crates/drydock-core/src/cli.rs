//! The command line of both programs: `--flag`, `--name value`, positionals, and `--` to end
//! the flags.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use crate::error::{Error, Result};

pub struct Spec {
    pub flags: &'static [&'static str],
    pub valued: &'static [&'static str],
    pub positionals: RangeInclusive<usize>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Parsed {
    pub positionals: Vec<String>,
    pub flags: BTreeSet<&'static str>,
    pub values: BTreeMap<&'static str, String>,
}

fn known(names: &'static [&'static str], name: &str) -> Option<&'static str> {
    names.iter().copied().find(|n| *n == name)
}

pub fn parse(spec: &Spec, mut args: impl Iterator<Item = String>) -> Result<Parsed> {
    let mut parsed = Parsed::default();
    let mut flags_ended = false;
    while let Some(arg) = args.next() {
        let name = arg.strip_prefix("--").filter(|_| !flags_ended);
        match name {
            None => parsed.positionals.push(arg),
            Some("") => flags_ended = true,
            Some(name) => {
                if let Some(flag) = known(spec.flags, name) {
                    if !parsed.flags.insert(flag) {
                        return Err(Error::usage(format!("--{name} given twice")));
                    }
                } else if let Some(flag) = known(spec.valued, name) {
                    let value = args
                        .next()
                        .ok_or_else(|| Error::usage(format!("--{name} needs a value")))?;
                    if parsed.values.insert(flag, value).is_some() {
                        return Err(Error::usage(format!("--{name} given twice")));
                    }
                } else {
                    return Err(Error::usage(format!("unknown option --{name}")));
                }
            }
        }
    }
    if !spec.positionals.contains(&parsed.positionals.len()) {
        return Err(Error::usage(format!(
            "expected {}..={} arguments, got {}",
            spec.positionals.start(),
            spec.positionals.end(),
            parsed.positionals.len()
        )));
    }
    Ok(parsed)
}
