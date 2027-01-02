# Destroy a server

Copy your compose files and units off the server first, if you want them again: they go with the apps' home folders.

1. In the Cloud tab, with the mark on the server, press `D`.
2. Read the plan. To delete the server's volume and all its data too, press `P`. **This can't be undone.**
3. Type the server's name and press Enter. If the volume goes too, you then type its name as well.

**What is deleted:** the machine with everything on its own disk, its apps with their addresses, accounts and home folders, and the apps' login keys.

**What stays:**

- **Its volume,** with `/data`. It goes on costing money. See [start again](#start-again-with-the-same-data).
- **The apps' secrets** in 1Password. If the server doesn't come back, [clean them up](../secrets.md#when-an-app-or-a-server-goes).

If it stops or fails, press `r`, or `D` on the server again.

## Start again with the same data

1. [Make a server](make.md), and under **Storage** choose the volume you kept.
2. [Add the app](../apps/addresses.md#add-an-app) with the name it had: it finds its `/data/<app>` as it was. The port may differ. To keep the old one, type it in the form.
3. If the server has its old name too, press `r` on the app's page for its secrets. Otherwise, [give them to it](../secrets/give.md) again.
4. [Set the app up to run](../apps/run.md) as before.

If `ssh` complains about a changed host key, run `ssh-keygen -R test1`.

## With the command

```sh
drydock server destroy test1
```

Add `--purge` to delete the volume and its data too.
