//! The one question the wait of an add asks: does a Service's name answer on the tailnet.

use std::time::Duration;

use drydock_core::process::{Cmd, Program, Runner};

/// What one look at a Service's name finds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Answers,
    NotAnswering,
    NameUnresolved,
}

// The longest one look waits. A first request to a new name waits for the server to fetch the
// name's certificate, which can take tens of seconds; the server keeps at it when a look gives
// up, so the next look finds it done.
const LONGEST_LOOK: u64 = 30;

// curl's exit status for a host it cannot resolve.
const COULD_NOT_RESOLVE: i32 = 6;

/// Makes one https request to `host` with curl, giving up after `within` (at most thirty seconds,
/// at least one). Any HTTP status answers: the request got as far as a finished TLS handshake,
/// which is where the first request of a person would have waited.
pub fn answers_over_https(runner: &Runner, host: &str, within: Duration) -> Service {
    let seconds = within.as_secs_f64().ceil() as u64;
    // `--disable` first: curl reads no ~/.curlrc of the person.
    let look = Cmd::new(Program::Curl)
        .args([
            "--disable",
            "--silent",
            "--output",
            "/dev/null",
            "--max-time",
        ])
        .arg(seconds.clamp(1, LONGEST_LOOK).to_string())
        .arg(format!("https://{host}/"));
    match runner.run(look).map(|done| done.status) {
        Ok(0) => Service::Answers,
        Ok(COULD_NOT_RESOLVE) => Service::NameUnresolved,
        _ => Service::NotAnswering,
    }
}
