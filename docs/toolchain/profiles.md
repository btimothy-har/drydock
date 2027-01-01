# Profiles

| Profile | Everywhere | On a Mac, also |
|---|---|---|
| `base`, always on | git with plain defaults and no name or email, delta; gh, op, curl, jq, ripgrep, fd, fzf, bat, tree, htop, zoxide, tldr, wget, ssh-copy-id; bash and zsh set up, with your login shell left as it is | Nix before Homebrew on the `PATH`; OpenTofu, which drydock needs; a weekly [clean-up of the Nix store](clean-up.md#cleaning-the-nix-store) |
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
