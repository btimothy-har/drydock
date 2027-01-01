# Remove an app

```sh
drydock app remove test1 web
```

Or press `x` on the app. It gets up to 5 minutes [to end](../apps.md#how-long-the-app-has-to-end), and its addresses stop working, those of its services too.

Its account, home folder, data, login key and secrets stay. To bring it back, [add it again](addresses.md#add-an-app) under the same name, then [load its secrets](../secrets/change.md).

## Delete its data too

```sh
drydock app remove test1 web --purge
```

Or press `P` on the plan. **This also deletes the account and its home folder, `/data/web` with everything in it, and the login key.** It can't be undone. What stays is the app's Environment and service account in 1Password: [clean them up](../secrets.md#when-an-app-or-a-server-goes) yourself.

If it stops or fails, run the same command again.
