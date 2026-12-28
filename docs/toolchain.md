# Toolchain

A toolchain is the set of tools and settings drydock gives the account you work in: the `admin` account on a server, and your own account on your Mac. It is made of profiles, which you pick per machine. drydock builds it with Nix and Home Manager.

## Profiles

| Profile | Everywhere | On a Mac, also |
|---|---|---|
| `base`, always on | git with plain defaults and no name or email, delta; gh, op, curl, jq, ripgrep, fd, fzf, bat, tree, htop, zoxide, tldr, wget, ssh-copy-id; bash and zsh set up, with your login shell left as it is | Nix before Homebrew on the `PATH`; OpenTofu, which drydock needs; a weekly [clean-up of the Nix store](#cleaning-the-nix-store) |
| `identity` | your name and email in git, taken from the Mac you run drydock on: see [your name and email in git](#your-name-and-email-in-git) | |
| `runtime` | node with pnpm as `npm`, bun, uv, podman, podman-compose, git-lfs. npm, pnpm, bun, `uv tool`, `uvx` and `uv pip` install nothing released less than 5 days ago; uv's project commands have no such limit | |
| `development` | everything in `runtime`, and go, rust, ruby, gnupg, tlaplus, universal-ctags, overmind. cargo, go and gem have no release-age limit | cmake, ninja, act, actionlint |
| `agents` | the coding agents omp, Pi and Claude Code. None of them can update itself: they move with the pinned packages. Claude Code and Pi have their own update check turned off; omp still says when a newer release is out, which only your own omp settings can turn off | |
| `desk` | a prompt (starship), lsd, ov as the pager for git and bat, yazi as file manager (`y`), lazygit with its look set, carapace completions, vim settings, `cat` as bat, yubikey-manager, speedtest | monospace fonts, and settings files for the Ghostty terminal and Herdr. It doesn't install either app |
| `private` | nothing on a server: a server is on your tailnet from its first start | an ssh server for your account, on your Mac's Tailscale address, or on the address you set, with key login only: `ssh -p 2222 <you>@<your Mac's Tailscale name or address>`, with a key listed in `~/.ssh/authorized_keys` on the Mac |

`--package <name>` adds any other package from [nixpkgs](https://search.nixos.org/packages) by its attribute name. Unfree packages, marked so on that page, aren't allowed. Some tools are in no profile, such as herdr-core: add them with `--package`, as in `--package herdr-core`.

If `base` finds `~/.config/op/plugins.sh`, every shell loads it. `op plugin init gh` writes that file and lets the GitHub client take its token from 1Password.

Everything a toolchain holds is readable by every account on its machine.

## Your name and email in git

`identity` sets git's name and email for the account a toolchain is for: yours on your Mac, `admin` on a server. drydock reads them from git on the Mac you run it on, from your `~/.gitconfig` or `~/.config/git/config`, and sets `user.name` and `user.email` in that account's plain `~/.gitconfig`. Every other setting in that file stays as it is.

If git on your Mac has no name or email, the plan stops before it changes anything and asks you to set them:

```sh
git config --global user.name "<your name>"
git config --global user.email <your email>
```

Then run the same command again.

The plan shows the step as the row `git: <name> <<email>>`, just before the toolchain is switched. drydock writes `~/.gitconfig` only when a value changes. On your Mac, if `~/.gitconfig` is a link, as an earlier Home Manager setup leaves it, drydock first replaces it with a plain file with the same settings.

No profile sets up commit signing. To sign your commits on your Mac, set it up in the 1Password app, but don't use its "Edit Automatically": that writes to `~/.config/git/config`, which the toolchain keeps read-only, and it fails. Copy the app's snippet into your `~/.gitconfig` instead; drydock keeps what is in it. To have git check signatures locally, set `gpg.ssh.allowedSignersFile` there to a file of your own. Servers don't sign.

## The packages' versions

Every package comes from one pinned revision of nixpkgs and of Home Manager, in `toolchain/flake.lock` in drydock's repository, except the coding agents of the `agents` profile, which come from a second pinned nixpkgs that follows a faster channel, so they know new models sooner. Each day, the repository moves the pin to the newest revisions at least 3 days old, and the agents' nixpkgs to the newest at least 1 day old. Each time drydock plans a toolchain, it reads the pin from the repository's `main` branch, so a machine gets the newest pin without a new drydock.

The toolchain row of a plan names the pin by the day of its nixpkgs, such as `toolchain: base, private · versions from 17 Dec`. When a change moves the machine to another day, the row ends with `was <day>`, the day of the versions the machine had until this run.

drydock takes the pin on `main` only if it pins the same sources as the pin drydock carries, each at a full revision with its hash, and none less than 3 days old (1 day for the agents' nixpkgs). If `main` can't be reached or its pin is refused, drydock keeps the newer of the pin the machine last switched to and the one it carries, and the row says why, such as `main could not be reached: kept the newest known`.

A newer pin can need a newer drydock. If a toolchain switch fails after the pin has moved, upgrade drydock and run the same command again.

## A server

Every new server gets a toolchain with `base` and `private`. Give it more profiles when you make it:

```sh
drydock server new test1 --profile development --profile desk --package sqlite
```

Change them with `p` on the server's page of the screen, or with the command below. Without a list, it brings the server's toolchain to the newest pinned versions and leaves the rest of the server alone. To bring the whole server up to date, its toolchain too, use [`drydock server update`](commands.md#server-update).

```sh
drydock toolchain <server> [--profile <profile>]... [--package <name>]... [--dry-run] [--yes] [--json]
drydock toolchain test1 --profile development
```

- Give each profile and each package its own flag. A list you give replaces the one kept on the server; a list you leave out stays as it is. To remove every extra package, remove them from the server's lists file, or, on a server without one, write the file with only the lists you keep.
- `base` and `private` are always on a server, so you don't need to give them.
- The lists are kept on the server, in the `admin` account's `~/.config/drydock/toolchain.json`, a JSON object with the fields `profiles` (the profiles besides `base` and `private`) and `packages`, such as `{"profiles": ["development", "desk"]}`. drydock writes the file whole, readable by `admin` only, before it changes the toolchain: `server new` with the toolchain it gives, and `drydock toolchain` when its plan shows it would. You can edit it over `ssh admin@<server>`, then run `drydock toolchain <server>`. A field that isn't one of these, a file that isn't valid JSON, or one `admin` can't read, stops the plan and says which server, which file and where in it.
- `drydock toolchain <server>` reads the lists from the server for every plan. If the server doesn't answer, there is no plan: check it is online, then run again. A server without the file, such as one made by an older drydock, starts from the toolchain it last switched to, or from `base` and `private` if it has none. That never includes `identity`: if the server had it, give it again with the server's other profiles, such as `--profile development --profile identity`, so that drydock goes on setting git's name and email there.
- 1Password no longer holds a server's lists: drydock ignores the `profiles` and `packages` fields of an older server's item and removes them the next time it writes the item.
- The plan says what changes: `install` the first time, `change` with the old and new versions, or `check … (unchanged)`, when nothing on the server changes.
- Neither a newer drydock nor a newer pin touches a server's toolchain until you run `drydock toolchain` or `drydock server update` for it.

The toolchain goes on the `admin` account only. It uses sudo for one thing, to set up the weekly [clean-up of the Nix store](#cleaning-the-nix-store), and doesn't touch the apps, their accounts or drydock's server program. Building it takes memory and disk space on the server, so a small server takes longest with `development`.

If `server new` fails at the toolchain, run the same `server new` again, with the same flags, to finish it. A `server new` gives the server the lists of its own flags, which are kept nowhere before its toolchain step. Once the toolchain is switched, a run again leaves it as it is, whatever lists you give. Change them with `drydock toolchain`.

## Your Mac

Before the first run:

1. Install [Nix](https://nixos.org/download/). drydock runs it from `/nix/var/nix/profiles/default/bin/nix`; if yours is elsewhere, set `DRYDOCK_NIX` to its absolute path.
2. For `private` with the Tailscale address, install the [Tailscale app](https://tailscale.com/download/mac), sign in, and turn on its command line in the app's settings. `DRYDOCK_TAILSCALE` names another `tailscale`. A Mac that isn't on a tailnet sets its own address instead, and needs none of this.
3. For `identity`, set your name and email in git on your Mac, as in [your name and email in git](#your-name-and-email-in-git).
4. If a shell file of yours holds a token or key in plain text, move it into a 1Password item and use it through `op`: a shell plugin, `op run` or an Environment.

Then run:

```sh
drydock toolchain --local --profile identity --profile development --profile desk
```

Run it as your own account, without sudo. Without Nix, drydock stops before it reads anything and says where to get it.

drydock shows the plan, waits for `y`, and switches your account's Home Manager profile. With `private`, the ssh server listens on the `address` of your Mac's file when it has one. Without one, drydock reads your Mac's Tailscale address for every plan, never keeps it in 1Password, and refuses an address that isn't one Tailscale gives out. An `address` of the file is used as it is: drydock doesn't check that it belongs to your Mac.

If drydock is stopped during a switch, the switch keeps running. Until it ends, the next run says so and asks you to run the same command again when it ends.

Your Mac's lists are kept in a file on your Mac, `$XDG_CONFIG_HOME/drydock/toolchain.json`, or `~/.config/drydock/toolchain.json` if `XDG_CONFIG_HOME` isn't set to an absolute path. Nothing of your Mac is kept in 1Password: `drydock toolchain --local` makes no `op` call. drydock makes the file the first time, readable by you only, and writes it whole each time the lists change. With no profile given then, the Mac gets `base` only. The plan row `record lists: <file>` shows when drydock would write it.

The file is one JSON object. You can edit it, then run `drydock toolchain --local`:

| Field | Value |
|---|---|
| `profiles` | the profiles besides `base`, as a list of names, such as `["desk"]` |
| `packages` | the extra packages, as a list of names |
| `address` | with `private`: the one address the ssh server listens on, IPv4 or IPv6, as text such as `"192.0.2.7"`; not `0.0.0.0` or `::`; your Mac's Tailscale address without it |
| `port` | with `private`: the port the ssh server listens on, as a number; `2222` without it |
| `forwards` | with `private`: more places an ssh login may forward to, besides any port on your Mac itself, which is always open; a list of `host:port` or `host:*` with a literal host; none without it |

drydock keeps `address`, `port` and `forwards` when it writes the file, and never makes `port` or `forwards`. On the Local tab of the screen, `a` opens the page "SSH server address": Space on "Listen on" chooses `Tailscale address` or `Custom IP`, and Custom IP shows a row for the address. Enter plans the toolchain with it; Tailscale address removes `address` from the file. A list you give on the command line replaces the one in the file; a list you leave out stays. A field that isn't one of these, an `address` that isn't one specific IP address, or a file that isn't valid JSON, stops the plan and says which file and where in it.

## Old versions

Each time drydock installs or changes a toolchain, it keeps the current version, and the one before it for 30 days from the switch. It removes the other versions older than 30 days, along with the files only they used, and the links of old versions whose files are already gone. It never touches another account's files. If the removal fails, the switch still counts as done, and drydock shows the warning, with the last lines of what went wrong, as notes of the run.

### Cleaning the Nix store

#### On your Mac

On your Mac, `base` cleans the Nix store every Sunday at 04:30, or when the Mac next wakes if it was asleep then. A Mac that was shut down waits for the next Sunday.

It first applies the 30-day rule above to your own Nix profile as well as to Home Manager's versions: each switch adds a version to both, and each keeps nearly all the other's files. The current version always stays, and so does the one before it for 30 days from the switch. If you installed something with `nix profile` yourself, its old versions follow the same rule; what is installed now stays. The system's own profile is never touched.

Then it runs Nix's `nix-collect-garbage`, which deletes what nothing uses: what `nix build`, `nix run` and `nix develop` fetched or built, and the build recipes Nix writes each time it works out a toolchain. What a `result` link points to stays, and so does what a running build uses, what a program has open, and the tools of an open `nix develop`.

You can lose:

- the tools of a `nix develop` or `nix shell` you have left, what `nix run` fetched, and builds made with `--no-link`. Nix downloads or builds them again the next time you use them, so they aren't there if you are offline. To keep a dev shell's tools, open it with `nix develop --profile <a file name>`
- tools you aren't running at that moment in a shell that macOS itself supplies, such as `nix shell` or `nix develop -c zsh` with `/bin/zsh`: macOS hides what such a shell uses. Leave it and open it again

macOS lets only you change an app signed by a registered developer, such as Ghostty, so the job leaves an old one in the store. If an earlier clean-up stopped partway at such an app, the job stops there too, and its log says `Operation not permitted`. To clear old apps, run `sudo nix-collect-garbage` in your terminal once, and let the terminal change apps if macOS asks.

The last run's log is `~/.local/state/drydock/store/clean-up.log`. If a run fails, nothing else changes, and the next one tries again.

#### On a server

A server cleans its store every Sunday at about 04:30, in its own time zone, or after its next start if it was off then. It removes versions older than 30 days by the same rule, from the toolchain of `admin`, from drydock's own account and from the container tools the apps share. Then it runs `nix-collect-garbage` for the whole server.

What running programs and containers use stays, and so does a store path that a running program was started with, or that is named in a unit file in an app's `~/.config/systemd/user`. A store path that an app names anywhere else, such as in a script, isn't kept: use the programs on its `PATH`, or give it a root with `nix build --out-link`.

While it runs, a drydock command that changes the server stops and says another run holds it: run the command again a few minutes later.

`drydock server new` sets the clean-up up on a new server, and `drydock toolchain <server>` on an older one. If that step fails, the toolchain is still switched, and drydock shows a warning. To see the last run, or to run it now:

```sh
ssh admin@<server> journalctl -u drydock-store-clean-up
ssh admin@<server> sudo systemctl start drydock-store-clean-up
```
