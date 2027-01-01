# Apps

An app is one thing you run on a server: a program, a container, or a compose file with several containers. drydock gives it an account of its own, a login key, and an address for each part that people open. What runs in the account is up to you.

1. [Add the app](apps/addresses.md#add-an-app) and choose who can reach it.
2. [Give it its secrets](secrets/give.md), if it has any.
3. [Log in](apps/log-in-and-deploy.md) with `ssh app-web@test1`, and [set it up to run](apps/run.md).

To take it down, see [remove an app](apps/remove.md).

## What the app has to do

- **Listen on its port,** on `127.0.0.1`. `drydock list` shows the port.
- **Start by itself,** from a systemd user unit that you enable: [examples](apps/run.md). Without one it stays down after the server restarts or its data moves to another volume.
- **Keep its data in `/data/<app>`,** on a server with a [volume](storage.md). Anything else, its home folder too, is lost when the server is destroyed.
- **Read its secrets from `/run/drydock/secrets/app-<app>/secrets.env`.** After a restart of the server the file can appear later than the app, so the app has to keep trying. The examples do.
- **Stop in time.**

## How long the app has to end

When the server restarts, when its data moves, when you remove the app, or when you destroy a server with a volume, the app is told to stop. It gets as long as it asks for, **up to 5 minutes**, and is then killed. A database often needs more than it gets without asking:

| What runs | How it asks for its time | Without asking |
|---|---|---|
| a systemd unit | `TimeoutStopSec=` in `[Service]` | 90 seconds |
| a container | `--stop-timeout` on `podman run`, or `StopTimeout=` in a Quadlet file | 10 seconds |

Both are in seconds. A container that a unit runs needs both, with a bit more for the unit.
