//! The one question a plain command may ask, and only on a terminal.

use std::io::{BufRead, Write};

use drydock_core::error::{Error, Result};

/// `yes` is `--yes`. With no terminal and no `yes` nothing is asked and nothing happens: the
/// error says so. Only `y` or `yes` (any case) is a yes; anything else, end of input included,
/// is a no.
pub fn confirm(
    question: &str,
    yes: bool,
    terminal: bool,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<bool> {
    let prompt = format!("{question} [y/N] ");
    ask(question, &prompt, yes, terminal, input, out, |answer| {
        matches!(answer.to_lowercase().as_str(), "y" | "yes")
    })
}

/// As `confirm`, for what cannot be undone: only the thing's own name, typed, is a yes.
pub fn confirm_name(
    name: &str,
    yes: bool,
    terminal: bool,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<bool> {
    let question = format!("Type {name} to remove it");
    let prompt = format!("{question}: ");
    ask(&question, &prompt, yes, terminal, input, out, |answer| {
        answer == name
    })
}

/// For what deletes a volume's data: only its name typed is a yes, `--yes` does not answer it,
/// and with no terminal nothing happens.
pub fn type_name(
    name: &str,
    terminal: bool,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<bool> {
    if !terminal {
        return Err(Error::failure(format!(
            "nothing was done: {name} is removed only when its name is typed on a terminal, and --yes does not stand in for it"
        )));
    }
    let question = format!("Type {name} to delete the volume and all data on it");
    let prompt = format!("{question}: ");
    ask(&question, &prompt, false, terminal, input, out, |answer| {
        answer == name
    })
}

fn ask(
    question: &str,
    prompt: &str,
    yes: bool,
    terminal: bool,
    input: &mut impl BufRead,
    out: &mut impl Write,
    accepted: impl Fn(&str) -> bool,
) -> Result<bool> {
    if yes {
        return Ok(true);
    }
    if !terminal {
        return Err(Error::failure(format!(
            "nothing was done: there is no terminal to ask \"{question}\"; run it with --yes"
        )));
    }
    write!(out, "{prompt}")
        .and_then(|()| out.flush())
        .map_err(|e| Error::failure(e.to_string()))?;
    let mut line = String::new();
    input
        .read_line(&mut line)
        .map_err(|e| Error::failure(e.to_string()))?;
    Ok(accepted(line.trim()))
}
