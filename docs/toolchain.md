# Toolchain

A toolchain is the set of tools and settings drydock gives the account you work in: the `admin` account on a server, and your own account on your Mac. It is made of profiles, which you pick per machine. drydock builds it with Nix and Home Manager.

## Profiles

| Profile | Everywhere | On a Mac, also |
|---|---|---|
| `base`, always on | git with plain defaults and no name or email, delta; gh, op, curl, jq, ripgrep, fd, fzf, bat, tree, htop, neovim, zoxide, tldr; tmux; bash and zsh set up, with your login shell left as it is | Nix before Homebrew on the `PATH`; OpenTofu, which drydock needs |
| `identity` | your name and email in git | commit signing with your key in 1Password |
| `development` | node with pnpm as `npm`, bun, uv, go, rust, ruby, the postgresql client, gnupg, git-lfs, lazygit, podman, tlaplus, universal-ctags, overmind, ruff; on a server, also herdr-core. npm, pnpm, bun, `uv tool`, `uvx` and `uv pip` install nothing released less than 5 days ago; uv's project commands, cargo, go and gem have no such limit | pinentry, cmake, ninja, act, actionlint, wget, ssh-copy-id |
| `desk` | a prompt (starship), tmux settings, lsd, ov as the pager for git and bat, yazi as file manager (`y`), lazygit's look and `lg` (lazygit that leaves you in the folder you left it in), carapace completions, vim settings, `cat` as bat, yubikey-manager, speedtest | monospace fonts, and settings files for the Ghostty terminal and Herdr. It doesn't install either app |
| `private` | nothing on a server: a server is on your tailnet from its first start | an ssh server for your account, on your Mac's Tailscale address only, with key login only: `ssh -p 2222 <you>@<your Mac's Tailscale name>`, with a key listed in `~/.ssh/authorized_keys` on the Mac |

`--package <name>` adds any other package from [nixpkgs](https://search.nixos.org/packages) by its attribute name. Unfree packages, marked so on that page, aren't allowed.

If `base` finds `~/.config/op/plugins.sh`, every shell loads it. `op plugin init gh` writes that file and lets the GitHub client take its token from 1Password.

## Your details in 1Password

`identity` reads the item `personal` in the vault, a Secure Note with these fields in its section `git`:

| Field | Value |
|---|---|
| `name` | your name, as git shows it |
| `email` | your email |
| `signing key` | optional, used on a Mac only: the public half of an SSH key kept in 1Password, one line such as `ssh-ed25519 AAAA…`. A mistyped key stops only the Mac's `identity` |

If the item doesn't exist yet, the plan has one row, `1Password create item: personal (empty: fill in name and email in its section git)`. Answer `y` and drydock makes the item empty and stops, without touching any server:

> fill in "name" and "email" in the section "git" of the item "personal", then run the same command again

Fill in the fields and run the same command again. Until both are filled in, the plan stops with the same request.

Your Mac signs commits through the 1Password app, so the private key never leaves 1Password. Servers don't sign.

Everything a toolchain holds is readable by every account on its machine. On a server with `identity`, every app's account can read your name and email.

## A server

Every new server gets a toolchain with `base` and `private`. Give it more profiles when you make it:

```sh
drydock server new test1 --profile development --profile desk --package sqlite
```

Change them, or bring an older server to this version of drydock, with:

```sh
drydock toolchain <server> [--profile <profile>]... [--package <name>]... [--dry-run] [--yes] [--json]
drydock toolchain test1 --profile development
```

- Give each profile and each package its own flag. A list you give replaces the one recorded; a list you leave out stays as it is. To remove every extra package, empty the `packages` field in 1Password.
- `base` and `private` are always on a server, so you don't need to give them.
- The lists are kept in the server's item, in its section `machine`, in the fields `profiles` and `packages`, as names separated by commas, such as `development, desk`. You can edit them there, then run `drydock toolchain <server>`.
- The plan says what changes: `install` the first time, `change` with the old and new versions, or `check … (unchanged)`, when nothing on the server changes.
- A newer drydock doesn't touch a server's toolchain until you run `drydock toolchain` for it.

The toolchain goes on the `admin` account only, without sudo. It doesn't touch the apps, their accounts or drydock's server program. Building it takes memory and disk space on the server, so a small server takes longest with `development`.

If `server new` fails at the toolchain, the server is still made: run `drydock toolchain <name>` or the same `server new` again to finish it. Run again, `server new` refuses lists other than the ones it recorded and tells you to use `drydock toolchain`.

On drydock's screen, `t` on a server runs `drydock toolchain` for it with its recorded lists. A server made from the screen gets `base` and `private` only: add profiles with the command, or in 1Password and then press `t`.

## Your Mac

Before the first run:

1. Install [Nix](https://nixos.org/download/). drydock runs it from `/nix/var/nix/profiles/default/bin/nix`; if yours is elsewhere, set `DRYDOCK_NIX` to its absolute path.
2. For `private`, install the [Tailscale app](https://tailscale.com/download/mac), sign in, and turn on its command line in the app's settings. `DRYDOCK_TAILSCALE` names another `tailscale`.
3. For signing with `identity`, import your SSH key into 1Password as an SSH Key item, and have the [1Password app](https://1password.com/downloads/mac) in `/Applications`: its signing helper signs your commits.
4. If a shell file of yours holds a token or key in plain text, move it into a 1Password item and use it through `op`: a shell plugin, `op run` or an Environment.

Then run:

```sh
drydock toolchain --mac --profile identity --profile development --profile desk
```

Run it as your own account, without sudo. Without Nix, drydock stops before it reads anything and says where to get it. The first run with `identity` makes the item `personal` and stops. Fill in `name`, `email` and `signing key` (the public half of your key, one line starting `ssh-`), as in [your details](#your-details-in-1password), and run the same command again.

drydock shows the plan, waits for `y`, and switches your account's Home Manager profile. With `private`, it reads your Mac's Tailscale address for every plan and never keeps it in 1Password. It refuses an address that isn't one Tailscale gives out.

If drydock is stopped during a switch, the switch keeps running. Until it ends, the next run says so and asks you to run the same command again when it ends.

Your Mac's lists are kept in the item `mac`, which drydock makes the first time. With no profile given then, the Mac gets `base` only. One `mac` item serves every Mac you use, so on a new Mac you install the prerequisites and drydock, and run `drydock toolchain --mac`.

`mac` holds `profiles` and `packages` in its section `machine`, as on a server. For `private`, you can add fields to its section `private`:

| Field | Value |
|---|---|
| `port` | the port the ssh server listens on; `2222` without it |
| `forwards` | the places an ssh login may forward to, as `host:port` or `host:*` with a literal host, separated by commas; none without it |

drydock never makes these fields, and removes one left empty the next time it writes the item.

## Old versions

Each time drydock installs or changes a toolchain, it keeps the current version, and the one before it for 30 days from the switch. It removes the other versions older than 30 days, along with the files only they used. It never touches another account's files. If the removal fails, the switch still counts as done, and drydock shows the warning as a note of the run.
