use std::process::ExitCode;

use drydock::commands::{dispatch, say};
use drydock::screen;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    match dispatch(&args, screen::run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            say(format_args!("drydock: {error}"));
            ExitCode::from(error.code as u8)
        }
    }
}
