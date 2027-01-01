# Secrets for an app

An app can have secrets, such as an API key or a database password. You type them into a 1Password Environment, and the server writes them to a file that only that app can read.

1. [Give the app its secrets](secrets/give.md), once.
2. Have [the app read them](secrets/give.md#how-the-app-reads-them).
3. [Change a secret](secrets/change.md) whenever you need to.

In 1Password Teams and Business, an owner or administrator may first have to let you make service accounts.

## If a token leaks

Whoever has an app's token can read all its secrets.

1. On 1password.com, choose **Developer**, then **Service accounts**, and open the account.
2. Under Token, choose **Rotate Token** and let the existing token expire **now**.
3. On the app's page in drydock, press `t` and paste the new token. Do this for every app that uses the account.
4. Somebody may have read the secrets: replace them where they come from, then [change them](secrets/change.md) in the Environment and restart the app.

## When an app or a server goes

The Environment and the service account always stay in 1Password. Add the app again under the same name, to a server of the same name, and press `r` on its page: it has its secrets back. After an `app remove --purge`, [give them to it](secrets/give.md) again, with the Environment you have.

If it doesn't come back, clean up:

1. On 1password.com, choose **Developer**, then **Service accounts**, and open the account. Under Token, choose **Revoke Token**. Leave an account that another app still uses.
2. In the 1Password app, open **Developer** > **View Environments**, choose the Environment, then **Manage Environment** > **Delete environment**. This can't be undone.
3. Delete the copy of the token that you saved, and after a `server destroy` also the item `service account <server> <app>` in drydock's vault.

## The daily limits

The server reads an app's secrets at most 12 times in 24 hours, and 1Password has [limits of its own](https://www.1password.dev/service-accounts/rate-limits) for all apps together. When one is reached, the app keeps the secrets it has, and a change has to wait.

## A container

See [run an app](apps/run.md#a-container).

## How long the app has to end

See [how long the app has to end](apps.md#how-long-the-app-has-to-end).
