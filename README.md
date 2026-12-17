# drydock

drydock is a Rust tool for running a personal cloud: it deploys new virtual machines and the apps on them. It was built for my personal stack, but anyone is welcome to use or fork drydock.

- **Private by default.** A VM is not exposed to the internet; it is reachable only inside a tailnet.
- **One account per app.** Each app runs under its own user account on the VM.
- **Public only when you choose.** Public access to an app goes through a Cloudflare Tunnel.
- **Nothing in git.** All secrets and server configuration are kept in 1Password.

> Early development: the commands are still landing.

## Stack

| | |
|---|---|
| Vultr | virtual machines |
| Tailscale | private network |
| Cloudflare Tunnels | public access to an app |
| 1Password | secrets, server configuration and infrastructure state |
| OpenTofu | infrastructure as code |
| Nix | replicable base server configuration |
| Podman | containerisation |

On your Mac, drydock needs OpenTofu, the 1Password command-line client, ssh and curl.

## Where data lives

Nothing is kept in git. Server configuration and infrastructure state are stored in 1Password, one item per server. While a command runs, the state sits in a private folder on your Mac (`$XDG_STATE_HOME/drydock/`) and is removed once it is stored in 1Password.

## Layout

- `crates/drydock/`: the program you run on your Mac
- `crates/drydock-core/`: code shared with the server program
- `recipe/`: what creates a server: OpenTofu and cloud-init
- `dev/`: the repository's own checks and their tests

## Licence

MIT. See `LICENSE`.
