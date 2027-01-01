# Apps

drydock makes an app's account and addresses, and puts nothing in the account to run. This is what it expects of what you run there.

1. **The app starts itself,** from an enabled systemd user unit of its own account, with any name. Without one it stays down after the server restarts or its data [moves to another volume](commands.md#moving-a-servers-data-to-another-volume). `podman` and `podman-compose` are on the unit's `PATH`.
2. **drydock never calls that unit,** or a container. It stops the account's systemd manager, and starts it again, and the units go with it. It also stops it when it removes the app or destroys the server.
3. **The app has up to 5 minutes to stop.** Its units and containers say [how long they need](secrets.md#how-long-the-app-has-to-end). After that, what is left is killed.
4. **Secrets,** if the app has any, are in `/run/drydock/secrets/app-<app>/secrets.env`. The file can appear after the app first tries to start, so the unit keeps trying until it is there. It can't order itself after `drydock-secrets.service`, which writes the file: that unit belongs to another account.
5. **When secrets change,** drydock [updates the file](secrets.md#change-a-secret-or-take-one-away) and restarts nothing.
6. **Data that has to last goes in `/data/<app>`,** on a server with a [volume](commands.md#storage). It moves with the volume.

## The units

A unit goes in `~/.config/systemd/user/` of the app's account, here `web.service`. Log in as `app-web`, then:

```sh
systemctl --user daemon-reload
systemctl --user enable web.service
systemctl --user start web.service
```

- [A program](secrets.md#a-systemd-user-unit)
- [One container](secrets.md#a-container)
- [A compose file](#a-compose-file), below

## A compose file

One user unit runs the whole compose file. This app `web` has two services, in `~/web/compose.yaml`:

```yaml
services:
  web:
    image: ghcr.io/example/web
    restart: on-failure
  db:
    image: ghcr.io/example/db
    restart: on-failure
    volumes:
      - /data/web/db:/var/lib/db
```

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
KillSignal=SIGKILL

[Install]
WantedBy=default.target
```

Make the folder of each volume first, here with `mkdir -p /data/web/db`. `/data/web` is there on a server with a [volume](commands.md#storage); without one, use a folder in the app's home. Then enable and start the unit, as [above](#the-units).

**Secrets.** The unit has podman read the file, so **every service gets every secret**, as it is in 1Password. Don't name `secrets.env` under `env_file:` in the compose file, and don't put a secret into `environment:` as `${NAME}`: podman-compose changes some values as it reads them (it expands `${HOME}`, takes quotes off and cuts at ` #`), and passes them on podman's command line, which other accounts of the server can read. After a [change of a secret](secrets.md#change-a-secret-or-take-one-away), `systemctl --user restart web` makes the containers again with the new values.

**Time to end.** The three `120` give every service two minutes: `--stop-timeout` when drydock stops the app's account, and each `--timeout` when the unit stops or makes the containers again. Without them it is 10 seconds. `TimeoutStopSec=` is a bit longer. All of them go up to [5 minutes](secrets.md#how-long-the-app-has-to-end). `KillSignal=SIGKILL` kills what is left in the unit once `ExecStop=` is done. The containers are not in it. Without the line, a helper that podman starts as the account stops holds the unit up for all of `TimeoutStopSec=`.

**A container that ends with an error** is started again because its service says `restart: on-failure`. Without that line it stays down, and the unit still shows `active`: it only starts and stops the containers, and doesn't watch them.
