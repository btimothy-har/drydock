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

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/btimothy-har/drydock/main/install.sh | sh
```

On a Mac with Apple silicon, this checks the download and installs `drydock` to `~/.local/bin/drydock`. What you need, how to update and how to build from source are in [install and update](docs/setup/install.md).

## Quick start

- Have a 1Password vault named `drydock` and accounts at Vultr and Tailscale (and at Cloudflare, for public apps).
- Run `drydock`. The first time, it asks for your keys.
- Make servers and add apps from its screen. Its keys are shown at the bottom.
- Everything can also be scripted from the command line.

More in [get started](docs/setup.md).

## Documentation

Read the manual at [drydock.playground.tools](https://drydock.playground.tools), for the newest release and each one since 0.11.0. Its source is in [docs/](docs/SUMMARY.md):

- [Get started](docs/setup.md): install drydock, what each account needs, and the first start
- [Servers](docs/servers.md): make, update, restart and destroy one
- [Storage](docs/storage.md): volumes, and moving a server's data
- [Apps](docs/apps.md): what drydock expects of an app, and how to run one
- [Secrets](docs/secrets.md): giving an app its secrets from 1Password
- [Toolchain](docs/toolchain.md): the tools drydock puts on your servers and your Mac
- [Reference](docs/reference.md): every command and flag, environment variables, where data lives

## Licence

MIT. See `LICENSE`.
