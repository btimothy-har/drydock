# Environment variables

| Variable | Meaning |
|---|---|
| `DRYDOCK_VAULT` | the vault's name; `drydock` if not set |
| `OP_ACCOUNT` | which 1Password account to use |
| `DRYDOCK_TOFU` | where `tofu` is |
| `DRYDOCK_OP`, `DRYDOCK_SSH`, `DRYDOCK_SSH_AGENT`, `DRYDOCK_SSH_ADD`, `DRYDOCK_CURL`, `DRYDOCK_TAILSCALE`, `DRYDOCK_GIT`, `DRYDOCK_DATE`, `DRYDOCK_OPEN` | where each of these programs is, if it isn't on your `PATH` |
| `DRYDOCK_NIX` | the absolute path of `nix`, if it isn't at `/nix/var/nix/profiles/default/bin/nix` |
| `XDG_STATE_HOME` | where drydock's folder on your Mac is (an absolute path) |
| `XDG_CONFIG_HOME` | where the file of your Mac's toolchain lists is kept (an absolute path) |
