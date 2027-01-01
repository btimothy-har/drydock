# drydock

drydock is a Rust tool for running a personal cloud: it deploys new virtual machines and the apps on them. It was built for my personal stack, but anyone is welcome to use or fork drydock.

- **Private by default.** A VM is not exposed to the internet; it is reachable only inside a tailnet.
- **One account per app.** Each app runs under its own user account on the VM.
- **Public only when you choose.** Public access to an app goes through a Cloudflare Tunnel.
- **Each app its own secrets.** A server loads an app's secrets from the app's 1Password Environment into a file only that app can read.
- **Nothing in git.** All secrets and server configuration are kept in 1Password; a server's toolchain lists are kept on the server itself.

## Stack

| | |
|---|---|
| Vultr | virtual machines and block storage |
| Tailscale | private network |
| Cloudflare Tunnels | public access to an app |
| 1Password | secrets, server configuration and infrastructure state |
| OpenTofu | infrastructure as code |
| Nix | replicable server configuration, and the tools on each machine |
| Podman | containerisation |

## Requirements

- OpenTofu 1.8 or newer
- the 1Password app and its command-line client
- ssh (with ssh-agent and ssh-add) and curl
- Rust 1.89 or newer, only to build from source
- Nix, only to give your Mac a toolchain

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/btimothy-har/drydock/main/install.sh | sh
```

On a Mac with Apple silicon, this checks the download and installs `drydock` to `~/.local/bin/drydock`.

### Update

```sh
drydock update
```

This replaces your `drydock` with the newest release, if there is a newer one. Your servers then get what is new with `u` on the screen, or `drydock server update <name>`.

### From source

```sh
git clone https://github.com/btimothy-har/drydock
cd drydock
cargo build --release --manifest-path crates/drydock/Cargo.toml
```

Any Mac can build it: put `crates/drydock/target/release/drydock` on your `PATH`, and servers then build their own program, which takes several minutes.

## Quick start

- Have a 1Password vault named `drydock` and accounts at Vultr and Tailscale (and at Cloudflare, for public apps).
- Run `drydock`. The first time, it asks for your keys.
- Make servers and add apps from its screen. Its keys are shown at the bottom.
- Everything can also be scripted from the command line.

More in [docs/setup.md](docs/setup.md).

## Documentation

- [Setup](docs/setup.md): what each account needs, and the first start
- [Commands](docs/commands.md): every command and flag, including storage
- [Apps](docs/apps.md): what drydock expects of an app, and the units that run it
- [Secrets](docs/secrets.md): giving an app its secrets from 1Password
- [Toolchain](docs/toolchain.md): the tools drydock puts on your servers and your Mac

## Licence

MIT. See `LICENSE`.
