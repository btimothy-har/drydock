# Reference

- [Every command and flag](commands.md)
- [List servers and apps](reference/list.md), also as JSON for scripts

## Environment variables

| Variable | Meaning |
|---|---|
| `DRYDOCK_VAULT` | the vault's name; `drydock` if not set |
| `OP_ACCOUNT` | which 1Password account to use |
| `DRYDOCK_TOFU`, `DRYDOCK_OP`, `DRYDOCK_SSH`, `DRYDOCK_TAILSCALE`, `DRYDOCK_GIT` | where `tofu`, `op`, `ssh`, `tailscale` or `git` is, if it isn't on your `PATH` |
| `DRYDOCK_NIX` | where `nix` is, if it isn't at `/nix/var/nix/profiles/default/bin/nix` |

## Where data lives

**In your 1Password vault:** everything drydock knows, so any Mac with drydock and that vault can do the same. Don't delete an item of something you still have.

- `settings`: your default region and size
- `operator`, `cloudflare`, `admin key`: the keys to your accounts and servers
- `server <name>`, `volume <name>`: one for each
- `login key <server> <app>`, and `service account <server> <app>` for an app with [secrets](secrets.md)

**On a server:** the apps' files and data. drydock makes no backup of them.

**On your Mac:** the choices for its [toolchain](toolchain/mac.md), in `~/.config/drydock/toolchain.json`, and working files in `~/.local/state/drydock/`. If a command stopped halfway, run it again before you delete those.
