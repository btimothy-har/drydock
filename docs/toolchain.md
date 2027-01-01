# Toolchain

A toolchain is a set of command-line tools with their settings, for the account you work in: `admin` on a server, and your own on [your Mac](toolchain/mac.md). You choose it by [profiles](toolchain/profiles.md), such as `development` or `desk`.

## On a server

Every server has the profile `base`. Add others when you [make it](servers/make.md), or later:

```sh
drydock toolchain test1 --profile development --profile desk --package sqlite
```

Or press `p` on the server's page. Your apps aren't touched.

- **The profiles you name replace the ones there are,** and so do the packages. If you name no profile, they stay, and the same for packages.
- `--package` adds any package from [nixpkgs](https://search.nixos.org/packages) by its name there, if its licence is free.
- To remove every extra package, edit `~/.config/drydock/toolchain.json` as `admin` on the server, then run `drydock toolchain test1`.
- `development` takes a small server a long time and much disk.

If it stops or fails, run the same command again. If that doesn't help, run `drydock update` first.

## The packages' versions

A machine gets newer versions only when you ask for them: with `drydock toolchain test1` or an [update of the server](servers/update.md), and on your Mac with `drydock toolchain --local`. They are then at least 3 days old, and the coding agents 1 day.

## Cleaning the Nix store

Every Sunday at 04:30, each machine deletes versions of its toolchain older than 30 days, and everything in the Nix store that nothing uses. If you use Nix yourself, that includes what `nix run` or a closed `nix develop` left. Nix fetches it again when you need it.

An app on a server shouldn't name a program by its path under `/nix/store`, as that may be deleted.

To see the last run on a server: `ssh admin@test1 journalctl -u drydock-store-clean-up`. On your Mac, the log is `~/.local/state/drydock/store/clean-up.log`. If it says `Operation not permitted`, an old app such as Ghostty is in the way: run `sudo nix-collect-garbage` in your terminal once.
