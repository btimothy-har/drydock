# Apps

drydock makes an app's account and addresses, and puts nothing in the account to run. This is what it expects of what you run there.

1. **The app starts itself,** from an enabled systemd user unit of its own account, with any name. Without one it stays down after the server restarts or its data [moves to another volume](storage/move.md). `podman` and `podman-compose` are on the unit's `PATH`.
2. **drydock never calls that unit,** or a container. It stops the account's systemd manager, and starts it again, and the units go with it. It also stops it when it removes the app or destroys the server.
3. **The app has up to 5 minutes to stop.** Its units and containers say [how long they need](#how-long-the-app-has-to-end). After that, what is left is killed.
4. **Secrets,** if the app has any, are in `/run/drydock/secrets/app-<app>/secrets.env`. The file can appear after the app first tries to start, so the unit keeps trying until it is there. It can't order itself after `drydock-secrets.service`, which writes the file: that unit belongs to another account.
5. **When secrets change,** drydock [updates the file](secrets/change.md) and restarts nothing.
6. **Data that has to last goes in `/data/<app>`,** on a server with a [volume](storage/volumes.md). It moves with the volume.

## How long the app has to end

The server stops an app's systemd user manager when it restarts or shuts down, when you remove the app, when `server destroy` unmounts the server's volume, and when `storage move` moves its data to another one. The app's units and containers say how long they get, **up to 5 minutes**. Then everything still running in the app's account is killed. An app that ends sooner holds nothing up. A volume's `/data` stays mounted until the app has ended, so it can still write there.

| What runs | How it asks for its time | Without asking |
|---|---|---|
| a systemd unit | `TimeoutStopSec=` in `[Service]` | 90 seconds |
| a container | `--stop-timeout` on `podman run`, or `StopTimeout=` in `[Container]` of a Quadlet file | 10 seconds |

Both are in seconds. A container run by a unit needs both: the container's time, and a `TimeoutStopSec=` in the unit that is a bit longer, so that podman can finish. A database that writes its data out as it ends is the usual reason to ask for more.

## Pages

- [Run an app](apps/run.md)
- [Add an app and its addresses](apps/addresses.md)
- [Log in and deploy](apps/log-in-and-deploy.md)
- [Remove an app](apps/remove.md)
