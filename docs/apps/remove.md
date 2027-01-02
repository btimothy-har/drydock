# Remove an app

1. In the Cloud tab, with the mark on the app, press `x`.
2. Press `y` on the plan. The app gets up to 5 minutes [to end](../apps.md#how-long-the-app-has-to-end), and its addresses stop working, those of its services too.

Its account, home folder, data, login key and secrets stay. To bring it back, [add it again](addresses.md#add-an-app) under the same name, then [load its secrets](../secrets/change.md).

If it stops or fails, press `r`.

## Delete its data too

Press `P` on the plan, and `y` on the one that follows. **This also deletes the account and its home folder, `/data/web` with everything in it, and the login key.** It can't be undone. What stays is the app's Environment and service account in 1Password: [clean them up](../secrets.md#when-an-app-or-a-server-goes) yourself.

## With the command

```sh
drydock app remove test1 web
```

Add `--purge` to delete its data too.
