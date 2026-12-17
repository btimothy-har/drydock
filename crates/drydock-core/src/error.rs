use std::fmt;

/// What a program exits with: `code` is 1 for a failure and 2 for a usage error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub code: i32,
    pub message: String,
}

impl Error {
    pub fn failure(m: impl Into<String>) -> Self {
        Error {
            code: 1,
            message: m.into(),
        }
    }

    pub fn usage(m: impl Into<String>) -> Self {
        Error {
            code: 2,
            message: m.into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::failure(e.to_string())
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
