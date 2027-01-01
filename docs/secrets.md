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
- The same, current drydock on every Mac you use: see [an older drydock](secrets/give.md#a-mac-with-an-older-drydock).

## Pages

- [Give an app its secrets](secrets/give.md)
- [Change a secret](secrets/change.md)
- [The daily limits](secrets/limits.md)
- [If a token leaks](secrets/leaked-token.md)
- [When an app or a server goes](secrets/cleanup.md)

## A container

A unit that runs a container with its secrets is in [run an app](apps/run.md#a-container).

## How long the app has to end

See [how long the app has to end](apps.md#how-long-the-app-has-to-end).
