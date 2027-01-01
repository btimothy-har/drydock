# Where data lives

Nothing is kept in git. The vault holds:

- one `settings` item
- one `server <name>` item per server, with its record and its OpenTofu state
- one `login key <server> <app>` item per app, an SSH Key item that 1Password makes
- one `service account <server> <app>` item per app that has [secrets](../secrets.md), with the token that reads its 1Password Environment. The secrets themselves are in the Environment, not in the vault
- one `volume <name>` item per volume, with its record and its OpenTofu state
- the `operator` and `admin key` items
- the `cloudflare` item, if you use public apps

On your Mac, drydock keeps a folder only you can read: `$XDG_STATE_HOME/drydock/`, or `~/.local/state/drydock/` if `XDG_STATE_HOME` isn't set to an absolute path. It holds:

- a lock that keeps two drydocks apart, the unpacked recipes (a server's and a volume's), which stay after a command, and your Mac's toolchain, if you use one
- while a command runs, the state of the server or volume it works on, in its own folder

That folder goes once 1Password holds the state inside it. If it holds a different state, it stays so you can look at it.

If you give your Mac a [toolchain](../toolchain.md), its lists are kept in one file, `$XDG_CONFIG_HOME/drydock/toolchain.json`, or `~/.config/drydock/toolchain.json` if `XDG_CONFIG_HOME` isn't set to an absolute path. Nothing of your Mac is kept in the vault.

A server holds the service account tokens of its own apps, in files only drydock's account there can read, and the apps' secrets in memory: see [secrets](../secrets.md).

A server's toolchain lists are kept on that server, in the `admin` account's `~/.config/drydock/toolchain.json`, not in its item: see [toolchain](../toolchain/server.md).
