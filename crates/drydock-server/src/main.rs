use std::io::{self, BufRead, IsTerminal};
use std::process::ExitCode;

use drydock_core::paths::Paths;
use drydock_core::process::Runner;
use drydock_server::run;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    // A terminal has no request to read and would wait for typing: it is empty input, which
    // `plan` and `apply` answer by saying where the request comes from.
    let stdin = io::stdin();
    let mut input: Box<dyn BufRead> = if stdin.is_terminal() {
        Box::new(io::empty())
    } else {
        Box::new(stdin.lock())
    };
    let result = run(
        &args,
        &Paths::from_env(),
        &Runner::server(),
        &mut input,
        &mut io::stdout().lock(),
    );
    match result {
        Ok(code) => ExitCode::from(code as u8),
        Err(error) => {
            eprintln!("drydock-server: {error}");
            ExitCode::from(error.code as u8)
        }
    }
}
