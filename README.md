# drydock

drydock is a Rust tool for running a personal cloud: it deploys new virtual machines and the apps on them. It was built for my personal stack, but anyone is welcome to use or fork drydock.

## Layout

- `crates/drydock/`: the program you run on your Mac
- `crates/drydock-core/`: code shared with the server program
- `crates/drydock-server/`: the program that runs on a server
- `recipe/`: what creates a server: OpenTofu and cloud-init
- `server/`: what a server is built from: its small Nix setup and units
- `dev/`: the repository's own checks and their tests

## Licence

MIT. See `LICENSE`.
