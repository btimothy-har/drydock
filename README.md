# drydock

drydock creates servers from your Mac and runs apps on them. A server is a small virtual machine that joins your private network; each app on it gets its own account and files and is reached on a private address or, when you choose, a public one. Everything drydock knows about a server is kept in your own 1Password vault.

## Status

drydock is under construction and has no usable command yet. What exists is the groundwork: the data model, the store in 1Password, the working folder with its lock, and the OpenTofu recipe that creates a server, embedded in the program.

## What it will need

On a Mac: OpenTofu, the 1Password command-line client, `ssh` and `curl`. Accounts at Vultr and Tailscale, and at Cloudflare for public addresses.

## Where its data lives

In a vault of your 1Password account: one item per server, holding its settings and OpenTofu's state. Nothing is kept in git. While a command runs, the state is in a private folder under `$XDG_STATE_HOME/drydock/` that only you can enter, and it is removed once the state is stored in the vault.

## Layout

- `crates/drydock-core/`: code shared by the programs (running processes, checked names and types).
- `crates/drydock/`: the program that runs on your Mac.
- `recipe/`: what creates a server: OpenTofu and cloud-init.
- `dev/`: the repository's own checks (the scan for secrets and personal data, the age check of dependencies) and their tests.
- `LICENSE`: MIT.

## Licence

MIT. See `LICENSE`.
