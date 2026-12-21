//! The rule for the two hashes a release build carries, shared with `build.rs` (which includes
//! this file by path) so the rule that fails the build is the one the tests run.

pub const X86_64_VAR: &str = "DRYDOCK_SERVER_SHA256_X86_64";
pub const AARCH64_VAR: &str = "DRYDOCK_SERVER_SHA256_AARCH64";

/// The hashes of the server program for x86_64 and aarch64 when both are given, `None` when neither
/// is (a build from a clone); an unset variable and an empty one are the same. Any other state
/// is an error naming the variable.
pub fn parse(
    x86_64: Option<&str>,
    aarch64: Option<&str>,
) -> Result<Option<(String, String)>, String> {
    fn given(value: Option<&str>) -> Option<&str> {
        value.filter(|v| !v.is_empty())
    }
    match (given(x86_64), given(aarch64)) {
        (None, None) => Ok(None),
        (Some(_), None) => Err(format!(
            "{AARCH64_VAR} is not set: set both server hashes or neither"
        )),
        (None, Some(_)) => Err(format!(
            "{X86_64_VAR} is not set: set both server hashes or neither"
        )),
        (Some(x86_64), Some(aarch64)) => {
            for (var, hash) in [(X86_64_VAR, x86_64), (AARCH64_VAR, aarch64)] {
                if hash.len() != 64 || !hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                {
                    return Err(format!("{var} is not 64 lowercase hex digits"));
                }
            }
            Ok(Some((x86_64.to_owned(), aarch64.to_owned())))
        }
    }
}
