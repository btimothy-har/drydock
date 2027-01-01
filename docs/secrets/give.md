# Give an app its secrets

You do this once per app, after you [added it](../apps/addresses.md#add-an-app).

1. Run `drydock` and press Enter on the app in the Cloud tab.
2. Press `s` and choose the Environment: a new one, or one you have. The app gets everything that is in it.
3. In the 1Password app, open **Developer** > **View Environments**, choose that Environment and type the secrets in.
4. Make a service account, which the server reads them with: press `o` on the app's page. On 1Password's website, choose no vault under **Vault access**, and only this app's Environment under **Environment access**.
5. Save the token in 1Password, as the website shows it only once. Then press `t` on the app's page, paste it and press Enter.
6. Press `y` on the plan. The page then lists the names of the app's secrets. If the app runs already, restart it.

If you stop halfway, open the page again. It shows what is still missing.

You can use one service account for several apps, but if its token leaks, the secrets of all of them do. You can't add an Environment to it later.

## How the app reads them

The secrets of the app `web` are in `/run/drydock/secrets/app-web/secrets.env`, one a line:

```
API_KEY=example
DATABASE_URL=postgres://web:example@localhost/web
```

The examples in [run an app](../apps/run.md) give them to the app as environment variables. Don't load the file with a shell's `source`, which changes some values.

- Type a value in 1Password as it is, with no quotes around it.
- A name has only letters, digits and `_`, and doesn't start with a digit. A value has one line. The server leaves out any other secret and says which.

### A value in a systemd unit

In a [unit without a container](../apps/run.md#a-systemd-user-unit), systemd changes a value that has a backslash, a quote at its start, or a space at its start or end. drydock names such secrets each time it reads them. Choose another value, or run the app in a container, where every value arrives as it is.
