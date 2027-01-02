# Your Mac

Give your own account on your Mac the same tools as your servers. Before the [first start](../setup/first-start.md), you can do it only [with the command](#with-the-command).

## Before the first time

1. Install [Nix](https://nixos.org/download/).
2. **Your shell files become read-only.** What is in `~/.zshrc`, `~/.zprofile`, `~/.zshenv`, `~/.bashrc`, `~/.bash_profile` and `~/.profile` is kept beside them as `.backup`, but no longer read. Move the lines you want into [`~/.config/drydock/shell.sh`](profiles/base.md#your-own-shell-lines), and tokens or keys into 1Password.
3. For the profile `identity`, [set your name and email in git](profiles/identity.md).
4. For the profile `private`, install the [Tailscale app](https://tailscale.com/download/mac), sign in, and turn on its command line in the app's settings.

## Choose your tools

1. Run `drydock` and press Tab for the Local tab, which shows what your Mac has.

   ![The Local tab: the toolchain of this Mac with its profiles, an extra package and the date of its versions, git's name and email, and the ssh server, which is off](../pictures/local.svg)
2. Press `p`. Space turns a profile on or off, and `base` is always on.
3. Press Enter for the plan, and `y` to do it.

For newer versions, press `u` in the Local tab. If it stops or fails, press `r`.

## The file with your choices

`~/.config/drydock/toolchain.json` holds what you chose. After editing it, press `u` in the Local tab:

```json
{"profiles": ["desk", "private"], "packages": ["sqlite"], "port": 2222}
```

Three fields are for [`private`](profiles/private.md):

| Field | Value |
|---|---|
| `address` | the IP address to log in at; your Mac's Tailscale address without it. You can also set it with `a` in the Local tab |
| `port` | the port to log in at; 2222 without it |
| `forwards` | where else a login may forward to, as a list of `host:port` or `host:*` |

## With the command

```sh
drydock toolchain --local --profile identity --profile development --package sqlite
```

The profiles you name replace the ones you have, and so do the packages. What you don't name at all stays. Without any, it brings newer versions.
