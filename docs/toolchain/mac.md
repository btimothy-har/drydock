# Your Mac

Give your own account on your Mac the same tools as your servers. You can do this before the [first start](../setup/first-start.md).

## Before the first time

1. Install [Nix](https://nixos.org/download/).
2. **Your shell files become read-only.** What is in `~/.zshrc`, `~/.zprofile`, `~/.zshenv`, `~/.bashrc`, `~/.bash_profile` and `~/.profile` is kept beside them as `.backup`, but no longer read. Move the lines you want into [`~/.config/drydock/shell.sh`](profiles/base.md#your-own-shell-lines), and tokens or keys into 1Password.
3. For the profile `identity`, [set your name and email in git](profiles/identity.md).
4. For the profile `private`, install the [Tailscale app](https://tailscale.com/download/mac), sign in, and turn on its command line in the app's settings.

## Choose your tools

```sh
drydock toolchain --local --profile identity --profile development --profile desk
```

Or run `drydock`, press Tab for the Local tab, then `p`.

Without a profile, you get `base`. The profiles you name replace the ones you have, and so do the packages. What you don't name at all stays.

For newer versions, run `drydock toolchain --local`, or press `u` on the Local tab. If it stops or fails, run the same command again.

## The file with your choices

`~/.config/drydock/toolchain.json` holds what you chose. After editing it, run `drydock toolchain --local`:

```json
{"profiles": ["desk", "private"], "packages": ["sqlite"], "port": 2222}
```

Three fields are for [`private`](profiles/private.md):

| Field | Value |
|---|---|
| `address` | the IP address to log in at; your Mac's Tailscale address without it |
| `port` | the port to log in at; 2222 without it |
| `forwards` | where else a login may forward to, as a list of `host:port` or `host:*` |
