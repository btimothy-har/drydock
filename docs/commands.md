# Commands

Every command that changes something, but for [`update`](setup/install.md#update), shows its plan, then asks first. Answer `y`, or pass `--yes`. A destroy asks you to type a name instead.

<!-- flags: written from the program, see AGENTS.md -->

| Flag | What it does |
|---|---|
| `--dry-run` | Show the plan and stop |
| `--yes` | Answer the question with yes. With no terminal and no `--yes`, nothing happens |
| `--json` | Print the plan, then one JSON line per event. It never asks, so add `--yes` to change anything |

<!-- end of flags -->

You need to have done the [first start](setup/first-start.md). Until then these commands stop with "the first start has not been done". `drydock help`, `drydock --version`, `drydock completion`, `drydock update`, `drydock list`, `drydock storage list` and `drydock toolchain --local` work without it.

If a run stops or fails, run the same command again. It carries on where it left off. A plain command ends with `finished: done`, `failed` or `stopped`. If drydock can't reach a server, it says `No response from <server>. Check it is online, then run again`.

`drydock help` lists the commands, and `--help` after any of them shows its flags and an example. Nothing is started then.

<!-- commands: written from the program, see AGENTS.md -->

## list

List the servers and apps, with each app's port and addresses. See [list servers and apps](reference/list.md).

```sh
drydock list [--json]
```

It asks 1Password only, so it doesn't say whether a server is online. An app's service has a row of its own.

| Flag | What it does |
|---|---|
| `--json` | Print one JSON document instead, with the same in fields that stay as they are |

## server new

Make a server. See [make a server](servers/make.md).

```sh
drydock server new <name> [--region <region>] [--size <size>] [--storage <GB|volume> [--standard]] [--profile <profile>]... [--package <name>]... [--dry-run] [--yes] [--json]
```

If a run stops or fails, run the same command again: it finishes the server and makes no second one.

| Flag | What it does |
|---|---|
| `--region <region>` | Where Vultr makes it. Without it, the one in your settings |
| `--size <size>` | The plan at Vultr. Without it, the one in your settings |
| `--storage <GB\|volume>` | Give it a volume: a number makes a new one of that many GB, a name takes a free one |
| `--standard` | Make the new volume of the standard kind, not performance |
| `--profile <profile>` | Install this profile of tools. May be given more than once |
| `--package <name>` | Install this Nix package too. May be given more than once |

## server update

Bring a whole server up to date. See [update a server](servers/update.md).

```sh
drydock server update <name> [--dry-run] [--yes] [--json]
```

This covers drydock's own program there, Ubuntu's packages, Tailscale and the toolchain. If it can restart the server, the plan says so.

## server restart

Restart a server. See [restart a server](servers/restart.md).

```sh
drydock server restart <name> [--dry-run] [--yes] [--json]
```

Its apps go down for a moment and come back.

## server destroy

Remove a server. See [destroy a server](servers/destroy.md).

```sh
drydock server destroy <name> [--purge] [--dry-run] [--yes] [--json]
```

Its apps go with it. A volume on it is kept, unless you give `--purge`. To confirm, you type the server's name.

| Flag | What it does |
|---|---|
| `--purge` | Delete its volume and the data on it too. You type the volume's name for that, and `--yes` doesn't answer it |

## app add

Add an app to a server. See [add an app](apps/addresses.md#add-an-app).

```sh
drydock app add <server> <app> [--port <port>] [--private] [--public <domain>] [--dry-run] [--yes] [--json]
```

Give `--private`, `--public` or both. Then log in to the app's own account with `ssh app-<app>@<server>` to run it.

| Flag | What it does |
|---|---|
| `--port <port>` | The port the app listens on. Without it, a free one |
| `--private` | Give it an address on your tailnet |
| `--public <domain>` | Give it an address under this domain, which anyone on the Internet can reach |

## app address

Change the addresses of an app, or of one of its services. See [change an app's addresses](apps/addresses.md#change-an-apps-addresses).

```sh
drydock app address <server> <app> [--private] [--public <domain>] [--dry-run] [--yes] [--json]
drydock app address <server> <app> --service <service> [--port <port>] [--private] [--public <domain>] [--dry-run] [--yes] [--json]
drydock app address <server> <app> --service <service> --remove [--dry-run] [--yes] [--json]
```

Name every address it is to have: one you leave out is turned off. The app keeps running.

| Flag | What it does |
|---|---|
| `--private` | Give it an address on your tailnet |
| `--public <domain>` | Give it an address under this domain, which anyone on the Internet can reach |
| `--service <service>` | Add or change this service, and leave the app's other addresses alone |
| `--port <port>` | The port of the service. Without it, a new service gets a free one |
| `--remove` | Remove the service |

## app secrets

Have the server read an app's secrets again. See [change a secret](secrets/change.md).

```sh
drydock app secrets <server> <app> [--dry-run] [--yes] [--json]
```

It never shows a value. A running app keeps the old ones until you restart it. An app gets its first secrets on its page on the screen.

## app remove

Take an app down. See [remove an app](apps/remove.md).

```sh
drydock app remove <server> <app> [--purge] [--dry-run] [--yes] [--json]
```

Its account, data and login key stay, unless you give `--purge`.

| Flag | What it does |
|---|---|
| `--purge` | Delete its account, data and login key too |

## storage list

List the volumes, and the server each is on. See [volumes](storage/volumes.md).

```sh
drydock storage list
```

## storage new

Make a volume. See [volumes](storage/volumes.md).

```sh
drydock storage new <name> <GB> [--standard] [--dry-run] [--yes] [--json]
```

It is made in the region of your settings, on no server yet.

| Flag | What it does |
|---|---|
| `--standard` | Make it of the standard kind, not performance |

## storage attach

Attach a volume to a server. See [volumes](storage/volumes.md).

```sh
drydock storage attach <name> <server> [--dry-run] [--yes] [--json]
```

The server mounts it at `/data`. An empty disk is formatted first, one that holds data never.

## storage grow

Make a volume larger. See [volumes](storage/volumes.md).

```sh
drydock storage grow <name> <GB> [--dry-run] [--yes] [--json]
```

The size is the new one in all, at least 5 GB more than now. A volume never gets smaller.

## storage move

Move a server's data to another volume. See [move a server to another volume](storage/move.md).

```sh
drydock storage move <old> <new> [--dry-run] [--yes] [--json]
```

The new volume takes the place of the old one on its server. The apps run while the data is copied, and are down while the last changes are copied and the two are compared.

## storage destroy

Delete a volume and the data on it. See [volumes](storage/volumes.md).

```sh
drydock storage destroy <name> [--dry-run] [--json]
```

To confirm, you type the volume's name. No flag answers that, so it needs a terminal.

## toolchain

Give a server, or this Mac, its tools. See [toolchain](toolchain.md).

```sh
drydock toolchain (<server> | --local) [--profile <profile>]... [--package <name>]... [--dry-run] [--yes] [--json]
```

The profiles you name replace the ones there are, and so do the packages. Name none of a kind, and those stay.

| Flag | What it does |
|---|---|
| `--local` | This Mac, for your own account. It needs no first start |
| `--profile <profile>` | Install this profile of tools. May be given more than once |
| `--package <name>` | Install this Nix package too. May be given more than once |

## update

Replace drydock on this Mac with the newest release. See [update](setup/install.md#update).

```sh
drydock update
```

It asks nothing and needs no first start. To update a server: `drydock server update`.

## completion

Print the script that completes drydock with Tab. See [completion with tab](setup/install.md#completion-with-tab).

```sh
drydock completion (zsh | bash)
```

On a Mac with a toolchain, your shells read it by themselves.

## `--version`

Print drydock's version. See [install and update](setup/install.md).

```sh
drydock --version
```

## help

List the commands, or show the help of one. See [commands](commands.md).

```sh
drydock help [<command>]
```

`--help` or `-h` anywhere in a command does the same, and then nothing is started.

<!-- end of commands -->

## More on two of them

### Deploying from GitHub Actions

See [deploying from GitHub Actions](apps/log-in-and-deploy.md#deploying-from-github-actions).

### Moving a server's data to another volume

See [move a server to another volume](storage/move.md).
