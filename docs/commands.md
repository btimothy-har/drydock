# Commands

Every command but [`update`](setup/install.md#update) shows its plan, then asks before it changes anything. Answer `y`, or pass `--yes`. A destroy asks you to type a name instead.

| Flag | What it does |
|---|---|
| `--dry-run` | shows the plan and stops |
| `--yes` | answers the question for you. With no terminal and no `--yes`, nothing happens |
| `--json` | prints the plan, then one JSON line per event. It never asks, so add `--yes` to change anything |

You need to have done the [first start](setup/first-start.md). Until then these commands stop with "the first start has not been done". `drydock --version`, `drydock update`, `drydock storage list` and `drydock toolchain --local` work without it.

If a run stops or fails, run the same command again. It carries on where it left off. A plain command ends with `finished: done`, `failed` or `stopped`. If drydock can't reach a server, it says `No response from <server>. Check it is online, then run again`.

## update

```sh
drydock update
```

Replaces drydock on your Mac with the newest release. See [update](setup/install.md#update).

## server new

```sh
drydock server new <name> [--region <region>] [--size <size>] [--storage <GB|volume> [--standard]] [--profile <profile>]... [--package <name>]...
```

Makes a server. See [make a server](servers/make.md).

## server update

```sh
drydock server update <name> [--dry-run] [--yes] [--json]
```

Brings a whole server up to date. See [update a server](servers/update.md).

## server restart

```sh
drydock server restart <name> [--dry-run] [--yes] [--json]
```

Restarts a server. See [restart a server](servers/restart.md).

## server destroy

```sh
drydock server destroy <name> [--purge]
```

Removes a server. See [destroy a server](servers/destroy.md).

## app add

```sh
drydock app add <server> <app> [--port <port>] [--private] [--public <domain>]
```

Adds an app to a server. See [add an app](apps/addresses.md#add-an-app).

### Deploying from GitHub Actions

See [deploying from GitHub Actions](apps/log-in-and-deploy.md#deploying-from-github-actions).

## app address

```sh
drydock app address <server> <app> [--service <service> [--port <port>]] [--private] [--public <domain>] [--dry-run] [--yes] [--json]
drydock app address <server> <app> --service <service> --remove [--dry-run] [--yes] [--json]
```

Changes the addresses of an app. See [change an app's addresses](apps/addresses.md#change-an-apps-addresses).

With `--service` it adds, changes or removes one [service of the app](apps/addresses.md#services-of-an-app), and leaves the app's other addresses alone. Without `--port`, a new service gets a free one.

## app remove

```sh
drydock app remove <server> <app> [--purge]
```

Takes an app down. See [remove an app](apps/remove.md).

## app secrets

```sh
drydock app secrets <server> <app> [--dry-run] [--yes] [--json]
```

Has the server read an app's secrets again. See [change a secret](secrets/change.md).

## storage

```sh
drydock storage new <name> <GB> [--standard]
drydock storage attach <name> <server>
drydock storage grow <name> <GB>
drydock storage move <old> <new>
drydock storage destroy <name>
drydock storage list
```

`new`, `attach`, `grow`, `move` and `destroy` take `--dry-run`, `--yes` and `--json`. `list` takes no flags. See [volumes](storage/volumes.md).

### Moving a server's data to another volume

See [move a server to another volume](storage/move.md).

## toolchain

```sh
drydock toolchain <server> [--profile <profile>]... [--package <name>]...
drydock toolchain --local [--profile <profile>]... [--package <name>]...
```

Gives a server's `admin` account, or your own account on your Mac, its tools. See [toolchain](toolchain.md).
