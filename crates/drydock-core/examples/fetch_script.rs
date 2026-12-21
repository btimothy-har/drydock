//! Prints the script the server runs to fetch its program, so a job can run it on a real Nix.

fn main() {
    print!("{}", drydock_core::paths::FETCH_SCRIPT);
}
