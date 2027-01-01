# Secrets for an app

An app can have secrets, such as an API key or a database password. You type them into a 1Password Environment, and the server loads them into a file that only that app can read. drydock on your Mac never sees a value.

Each app has three things of its own:

- **an Environment** in 1Password, which holds the secrets
- **a service account token**, with which the server reads that Environment
- **a file** on the server, `/run/drydock/secrets/app-<app>/secrets.env`

Several apps on one server don't share any of them unless you want them to. An app that uses no secrets needs none of this.

## What you need

- 1Password's command-line client 2.43.0 or newer on your Mac.
- An account at 1Password in which you may make service accounts. With 1Password Teams and Business, only owners and administrators may, unless they allowed others to.
- The same, current drydock on every Mac you use: see [an older drydock](#a-mac-with-an-older-drydock).

## Give an app its secrets

You do this once per app. The app must be on the server already ([`drydock app add`](commands.md#app-add)).

1. Run `drydock`, go to the Cloud tab and press Enter on the app's row. The app's page opens.
2. Press `s`, then choose the Environment: a new one, which drydock makes and names `drydock <server> <app>`, or one you have. The app gets everything that is in it.
3. In the 1Password app, open **Developer** > **View Environments**, choose the Environment and type the secrets in.
4. Make the service account, as [below](#make-the-service-account), and copy its token.
5. Back on the app's page, press `t`, paste the token and press Enter. drydock shows dots and a count of characters, never the token.
6. drydock shows its plan. Press `y`. The server gets the token and reads the secrets, and the page lists their names.

The token can only be given on this page. No command takes it. drydock keeps it in its vault, in the item `service account <server> <app>`.

If you stop halfway, open the page again. It shows what is still missing.

## Make the service account

1Password has no command that gives a service account an Environment, so you do this part on its website.

1. Press `o` on the app's page, or open [Create a Service Account](https://start.1password.com/developer-tools/infrastructure-secrets/serviceaccount/?source=dev-portal). By hand, it is **Developer** > **Directory**, **Other** under Infrastructure Secrets Management, then **Create a Service Account**.
2. **Set up your service account:** give it a name. drydock's page suggests `drydock <server> <app>`. It doesn't need to create vaults.
3. **Vault access:** choose none.
4. **Environment access:** under **Choose environments**, tick this app's Environment and no other.
5. **Save service account token:** save the token in 1Password, then copy it. The website shows it only once.

A service account can't be changed later. To let it read another Environment, you make a new one.

### One service account for several apps

You can tick several Environments under **Choose environments** and give the same token on the page of each of those apps. That saves work, and costs this:

- Whoever gets hold of the token can read the secrets of all those apps.
- If it leaks, you give a new token on the page of each of them.
- For a further app you need a new service account, since the old one can't be changed.

## Change a secret, or take one away

Change, add or delete the secret in the Environment in the 1Password app. Then have the server read it again, with `r` on the app's page or with:

```sh
drydock app secrets <server> <app>
```

It ends with the names of the secrets the app now has.

**A running app keeps the old values until you restart it.** drydock doesn't restart it for you. A container has to be made again: `podman restart` keeps the values it was made with.

To take all secrets away, delete them all in the Environment and read again. If the server then says that it doesn't understand the answer and leaves the file as it was, keep one secret with a harmless value in the Environment.

## How the app reads them

The file holds one `NAME=value` line per secret:

```
API_KEY=example
DATABASE_URL=postgres://web:example@localhost/web
```

- Only the app's own account, `app-<app>`, can read it, besides root and drydock's own account on the server.
- Each value is exactly what is in 1Password. Type it there as it is, with no quotes around it and no backslashes added.
- A name may hold letters, digits and `_`, and can't start with a digit. The server leaves out a secret with another name, one whose name occurs twice and one whose value has several lines, and says which.
- Don't load the file with a shell's `source`: the shell would act on a `$`, a quote or a space in a value.

### A systemd user unit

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

systemd reads some values differently from how they are in the file:

| A value with | What the app gets | What to do |
|---|---|---|
| a backslash, such as `a\b` | the value without it, `ab` | choose another password |
| quotes around it, or one at its start | the value without the quotes | take them out in 1Password |
| a space or tab at its start or end | the value without it | choose another password |
| a quote at its start that is never closed, or a backslash at its end | the secrets after it become part of this value, and the app doesn't get them | change it before you use the file |

Everything else arrives as it is: JSON, `$`, `#`, `%` and quotes further in. Each time the server reads the secrets, it names the ones systemd would change. If you can't change such a value, run the app in a container: podman changes none of them.

### A container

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

[Install]
WantedBy=default.target
```

### A compose file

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

[Install]
WantedBy=default.target
```

Make the folder of each volume first, here with `mkdir -p /data/web/db`. `/data/web` is there on a server with a [volume](commands.md#storage); without one, use a folder in the app's home. Then, logged in as `app-web`:

```sh
systemctl --user daemon-reload
systemctl --user enable web.service
systemctl --user start web.service
```

**Secrets.** The unit has podman read the file, so **every service gets every secret**, as it is in 1Password. Don't name `secrets.env` under `env_file:` in the compose file, and don't put a secret into `environment:` as `${NAME}`: podman-compose changes some values as it reads them (it expands `${HOME}`, takes quotes off and cuts at ` #`), and passes them on podman's command line, which other accounts of the server can read. After a [change of a secret](#change-a-secret-or-take-one-away), `systemctl --user restart web` makes the containers again with the new values.

**Time to end.** The three `120` give every service two minutes: `--stop-timeout` when drydock stops the app's account, and each `--timeout` when the unit stops or makes the containers again. Without them it is 10 seconds. `TimeoutStopSec=` is a bit longer. All of them go up to [5 minutes](#how-long-the-app-has-to-end).

**A container that ends with an error** is started again because its service says `restart: on-failure`. Without that line it stays down, and the unit still shows `active`: it only starts and stops the containers, and doesn't watch them.

### How long the app has to end

The server stops an app's systemd user manager when it restarts or shuts down, when you remove the app, when `server destroy` unmounts the server's volume, and when `storage move` moves its data to another one. The app's units and containers say how long they get, **up to 5 minutes**. Then everything still running in the app's account is killed. An app that ends sooner holds nothing up. A volume's `/data` stays mounted until the app has ended, so it can still write there.

| What runs | How it asks for its time | Without asking |
|---|---|---|
| a systemd unit | `TimeoutStopSec=` in `[Service]` | 90 seconds |
| a container | `--stop-timeout` on `podman run`, or `StopTimeout=` in `[Container]` of a Quadlet file | 10 seconds |

Both are in seconds. A container run by a unit needs both: the container's time, and a `TimeoutStopSec=` in the unit that is a bit longer, so that podman can finish. A database that writes its data out as it ends is the usual reason to ask for more.

## After a restart of the server

The file is kept in memory, so it is gone after a restart. The server reads every app's secrets again as it starts, by itself.

Your app may start before its file is there. Then:

- a systemd unit with `EnvironmentFile=` fails to start
- `podman run --env-file` fails
- the `ExecStartPre=` of the compose unit fails

systemd gives up after five quick tries, and the app would stay down. The lines `Restart=on-failure`, `RestartSec=10` and `StartLimitIntervalSec=0` in the examples of units prevent that: the app is tried every 10 seconds until its file is there. An app that reads the file itself has to wait for it too.

If 1Password can't be reached, or the daily requests are used up, the server tries again every 10 minutes, within the limits below.

If one app's token is refused, the other apps still get their secrets.

## The daily limits

1Password limits how many requests all service accounts of your 1Password account make in 24 hours, together:

| Your 1Password account | Requests in 24 hours |
|---|---|
| 1Password, 1Password Families | 1,000 |
| 1Password Teams | 5,000 |
| 1Password Business | 50,000 |

There are hourly limits per token as well. The current numbers are on [1Password's page](https://www.1password.dev/service-accounts/rate-limits).

drydock's server program holds back so that it doesn't use them up:

- It tries at most 12 times in 24 hours for each app. A new token starts the count again.
- It reads nothing while fewer than 100 requests are left, or while 1Password says that there were too many.

The secrets an app already has stay in its file meanwhile.

## If a token leaks

1. Sign in on 1password.com, choose **Developer**, then **Service accounts**, and open the account.
2. Under Token, choose **Rotate Token** and let the existing token expire **now**. The new token can read the same Environments.
3. On the app's page in drydock, press `t` and paste the new token. Do this for every app that uses the account.
4. Whoever had the token may have read the secrets. Replace them where they come from, change them in the Environment, [read them again](#change-a-secret-or-take-one-away) and restart the app.

## When an app or a server goes

| You run | The token drydock keeps | The Environment and the service account |
|---|---|---|
| `app remove` | stays | stay |
| `app remove --purge` | deleted | stay |
| `server destroy` | stays | stay |

drydock never deletes an Environment or a service account. The plan of a purge and of a destroy says what stays.

**A server made again** gets the secrets back without a new token. Make it with [`server new`](commands.md#server-new), add the app under the same name, then press `r` on its page or run `drydock app secrets <server> <app>`.

**If it doesn't come back,** or you no longer need an app's secrets, clean up:

1. On 1password.com, choose **Developer**, then **Service accounts**, and open the account. Under Token, choose **Revoke Token**: from then on it can read nothing. Delete the account too, if the page offers it. Leave an account that another app still uses.
2. In the 1Password app, open **Developer** > **View Environments**, choose the Environment, then **Manage Environment** > **Delete environment**. This can't be undone.
3. After a `server destroy`, delete the items `service account <server> <app>` in drydock's vault, and the item in which you saved the token yourself.

## A Mac with an older drydock

A drydock from before this feature can't change the apps or the volume of a server whose apps have secrets. The server refuses it with a message about an unknown field, and none of the server's apps change. It also doesn't say what a purge or a destroy leaves behind, and a purge leaves the kept token. [Update it](../README.md#install), then run the same command again.
