# Your Mac

Before the first run:

1. Install [Nix](https://nixos.org/download/). drydock runs it from `/nix/var/nix/profiles/default/bin/nix`; if yours is elsewhere, set `DRYDOCK_NIX` to its absolute path.
2. For `private` with the Tailscale address, install the [Tailscale app](https://tailscale.com/download/mac), sign in, and turn on its command line in the app's settings. `DRYDOCK_TAILSCALE` names another `tailscale`. A Mac that isn't on a tailnet sets its own address instead, and needs none of this.
3. For `identity`, set your name and email in git on your Mac, as in [your name and email in git](profiles/identity.md#your-name-and-email-in-git).
4. If a shell file of yours holds a token or key in plain text, move it into a 1Password item and use it through `op`: a shell plugin, `op run` or an Environment. Your other shell lines go in [`~/.config/drydock/shell.sh`](profiles/base.md#your-own-shell-lines), as the switch makes your shell files read-only.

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
