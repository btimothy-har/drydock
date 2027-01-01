# Destroy a server

```sh
drydock server destroy test1
```

Or press `D` on the server. You type the server's name to confirm.

**What is deleted:** the machine with everything on its own disk, its apps with their addresses, accounts and home folders, and the apps' login keys.

**What stays:**

- **Its volume,** with `/data`. It goes on costing money. See [start again](#start-again-with-the-same-data).
- **The apps' secrets** in 1Password. If the server doesn't come back, [clean them up](../secrets.md#when-an-app-or-a-server-goes).

To delete the volume and all its data too, add `--purge`, or press `P` on the plan. You then type the volume's name as well. This can't be undone.

If it stops or fails, run the same command again.

## Start again with the same data

Keep a copy of your compose files and units, as they go with the home folders. Then:

```sh
drydock server new test1 --storage test1-data
drydock app add test1 web --private
```

An app with the same name finds its `/data/<app>` as it was. If the server has its old name too, press `r` on the app's page for its secrets. Then [set the app up to run](../apps/run.md) as before. Check its ports with `drydock list`, as they may differ: to keep the old ones, give `--port`.

If `ssh` complains about a changed host key, run `ssh-keygen -R test1`.
