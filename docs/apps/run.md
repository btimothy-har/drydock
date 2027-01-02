# Run an app

[Add the app](addresses.md#add-an-app) first, then [log in](log-in-and-deploy.md) as `app-web`. Pick the example that fits, and change the names in it:

- [a program](#a-systemd-user-unit)
- [one container](#a-container)
- [a compose file](#a-compose-file), for several containers

If the app has no [secrets](../secrets.md), leave out the lines `EnvironmentFile=` and `ExecStartPre=`, and `--env-file` with the path after it.

## The units

Each example is a systemd user unit, which starts the app with the server. Save it as `~/.config/systemd/user/web.service` in the app's account (make the folder first), then:

```sh
systemctl --user daemon-reload
systemctl --user enable web.service
systemctl --user start web.service
```

`systemctl --user restart web` restarts the app, and `systemctl --user status web` shows how it is.

Keep these lines of the examples:

- `Restart=`, `RestartSec=` and `StartLimitIntervalSec=0` have the app try again until its secrets are there.
- `TimeoutStopSec=` is how long the app has [to end](../apps.md#how-long-the-app-has-to-end).
- `KillMode=process`, with containers, lets them end in time.

## Images

`podman` and `podman-compose` are there in every app's account. A restart keeps the image the app has. For a newer one, run `podman pull <image>`, or `podman-compose pull` in the compose file's folder, and then restart.

For a private registry, log in once in the app's account, in a way that outlasts a restart of the server:

```sh
mkdir -p ~/.config/containers
podman login --authfile ~/.config/containers/auth.json ghcr.io
```

## A systemd user unit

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

systemd changes a few values, such as one with a backslash: see [how the app reads them](../secrets/give.md#how-the-app-reads-them).

## A container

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

## A compose file

This app `web` runs three containers from `~/web/compose.yaml`. People open two of them: `web` at the app's own address, and `admin` at that of its [service](addresses.md#services-of-an-app) `admin`.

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

- **Ports:** put the ports drydock gave your addresses in place of 18080 and 18081. The Cloud tab shows them. In `127.0.0.1:18081:8080`, 8080 is the one the program listens on in its container. **Keep the `127.0.0.1`,** or the container's port is open on all of the server's networks.
- **A container that only the others use,** like `db`, needs no port and no address.
- **Make the folder of each volume** before the first start, here with `mkdir -p /data/web/db`. On a server without a [volume](../storage.md), use a folder in the app's home instead.
- **Keep `restart: on-failure`:** without it, a container that ends with an error stays down.

The unit:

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

**Secrets.** Every container gets all of the app's secrets as environment variables. Don't pass them in the compose file as well, with `env_file:` or `${NAME}`: that can change a value, and lets other accounts on the server read it.

**Time to end.** Each container gets two minutes here. For another time, change all three `120`, and keep `TimeoutStopSec=` a bit longer, up to 5 minutes.
