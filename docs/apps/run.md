# Run an app

The app must be on the server first: see [add an app](addresses.md#add-an-app).

## The units

A unit goes in `~/.config/systemd/user/` of the app's account, here `web.service`. Log in as `app-web`, then:

```sh
systemctl --user daemon-reload
systemctl --user enable web.service
systemctl --user start web.service
```

- [A program](#a-systemd-user-unit)
- [One container](#a-container)
- [A compose file](#a-compose-file), below

## A systemd user unit

In the app's account, in `~/.config/systemd/user/web.service`:

```ini
[Unit]
Description=web
StartLimitIntervalSec=0

[Service]
EnvironmentFile=/run/drydock/secrets/app-web/secrets.env
ExecStart=%h/web/server
Restart=on-failure
RestartSec=10
TimeoutStopSec=120

[Install]
WantedBy=default.target
```

What such a unit does to some values of a secret is in [how the app reads them](../secrets/give.md#a-value-in-a-systemd-unit).

## A container

Give podman the file with `--env-file`:

```sh
podman run --rm --replace --name web --env-file /run/drydock/secrets/app-web/secrets.env ghcr.io/example/web
```

As a systemd user unit, so that it starts with the server:

```ini
[Unit]
Description=web
StartLimitIntervalSec=0

[Service]
ExecStart=/usr/bin/env podman run --rm --replace --name web --stop-timeout 120 --env-file /run/drydock/secrets/app-web/secrets.env ghcr.io/example/web
ExecStop=/usr/bin/env podman stop web
Restart=on-failure
RestartSec=10
TimeoutStopSec=150
KillMode=process

[Install]
WantedBy=default.target
```

With `KillMode=process` the unit is done when `ExecStop=` is. Without the line, a helper that podman starts as the account stops holds the unit up for all of `TimeoutStopSec=`, at every restart of the server.

## A compose file

One user unit runs the whole compose file. This app `web` runs three containers, from `~/web/compose.yaml`. People open two of them: `web` at the app's own address, and `admin` at that of its [service](addresses.md#services-of-an-app) `admin`.

```yaml
services:
  web:
    image: ghcr.io/example/web
    restart: on-failure
    ports:
      - "127.0.0.1:18080:8080"
  admin:
    image: ghcr.io/example/admin
    restart: on-failure
    ports:
      - "127.0.0.1:18081:8080"
  db:
    image: ghcr.io/example/db
    restart: on-failure
    volumes:
      - /data/web/db:/var/lib/db
```

**Ports.** In `127.0.0.1:18081:8080`, 18081 is the port drydock gave the address, and 8080 the one the program listens on in its container. Both addresses' ports are on the app's page on the screen: press `a`. Keep the `127.0.0.1`: without it the container's port listens on all of the server's networks, and not only for drydock's addresses. A container that only the others use, like `db`, needs no port and no address.

What a compose file calls a service is one container. In drydock, a service is a further address of the app. They need not have the same name.

The unit is `~/.config/systemd/user/web.service`:

```ini
[Unit]
Description=web
StartLimitIntervalSec=0

[Service]
Type=oneshot
RemainAfterExit=yes
WorkingDirectory=%h/web
ExecStartPre=/usr/bin/test -f /run/drydock/secrets/app-web/secrets.env
ExecStart=/usr/bin/env podman-compose "--podman-run-args=--stop-timeout 120 --env-file /run/drydock/secrets/app-web/secrets.env" up -d --force-recreate --timeout 120
ExecStop=/usr/bin/env podman-compose stop --timeout 120
Restart=on-failure
RestartSec=10
TimeoutStopSec=150
KillMode=process

[Install]
WantedBy=default.target
```

Make the folder of each volume first, here with `mkdir -p /data/web/db`. `/data/web` is there on a server with a [volume](../storage/volumes.md); without one, use a folder in the app's home. Then enable and start the unit, as [above](#the-units).

**Secrets.** The unit has podman read the file, so **every container gets every secret**, as it is in 1Password. Don't name `secrets.env` under `env_file:` in the compose file, and don't put a secret into `environment:` as `${NAME}`: podman-compose changes some values as it reads them (it expands `${HOME}`, takes quotes off and cuts at ` #`), and passes them on podman's command line, which other accounts of the server can read. After a [change of a secret](../secrets/change.md), `systemctl --user restart web` makes the containers again with the new values.

**Time to end.** The three `120` give every container two minutes: `--stop-timeout` when drydock stops the app's account, and each `--timeout` when the unit stops or makes the containers again. Without them it is 10 seconds. `TimeoutStopSec=` is a bit longer. All of them go up to [5 minutes](../apps.md#how-long-the-app-has-to-end). `KillMode=process` is there for the same reason as with [one container](#a-container).

**A container that ends with an error** is started again because the compose file says `restart: on-failure` for it. Without that line it stays down, and the unit still shows `active`: it only starts and stops the containers, and doesn't watch them.

## After a restart of the server

The [secrets](../secrets.md) file is kept in memory, so it is gone after a restart. The server reads every app's secrets again as it starts, by itself.

Your app may start before its file is there. Then:

- a systemd unit with `EnvironmentFile=` fails to start
- `podman run --env-file` fails
- the `ExecStartPre=` of the [compose unit](#a-compose-file) fails

systemd gives up after five quick tries, and the app would stay down. The lines `Restart=on-failure`, `RestartSec=10` and `StartLimitIntervalSec=0` in the examples of units prevent that: the app is tried every 10 seconds until its file is there. An app that reads the file itself has to wait for it too.

If 1Password can't be reached, or the daily requests are used up, the server tries again every 10 minutes, within [the limits](../secrets/limits.md).

If one app's token is refused, the other apps still get their secrets.
