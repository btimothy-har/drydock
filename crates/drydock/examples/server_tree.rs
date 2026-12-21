//! Writes the tar of the server's tree to standard output: the bytes `drydock` stages on a server.
//! CI pipes it to `tar -x` and builds what comes out, as a server does.

use std::io::Write;

fn main() -> std::io::Result<()> {
    let tar = drydock::server_tree::tar().map_err(|e| std::io::Error::other(e.message))?;
    std::io::stdout().write_all(&tar)
}
