use std::process::ExitCode;

use drydock::commands::{COMMANDS, dispatch, say};
use drydock_core::error::Error;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let no_screen = || {
        Err(Error::usage(
            "drydock needs a command: server new <name> or server destroy <name>",
        ))
    };
    match dispatch(&args, COMMANDS, no_screen) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            say(format_args!("drydock: {error}"));
            ExitCode::from(error.code as u8)
        }
    }
}
