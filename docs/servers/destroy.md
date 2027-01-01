# Destroy a server

```sh
drydock server destroy test1
```

Or press `D` on the server. You type the server's name to confirm.

**What is deleted:** the machine with everything on its own disk, its apps with their addresses, accounts and home folders, and the apps' login keys.

**What stays:**

- **Its volume,** with `/data`. It goes on costing money. [Attach it](../storage/volumes.md) to another server, or make a new server with it: `drydock server new test2 --storage test1-data`.
- **The apps' secrets** in 1Password. If the server doesn't come back, [clean them up](../secrets.md#when-an-app-or-a-server-goes).

To delete the volume and all its data too, add `--purge`, or press `P` on the plan. You then type the volume's name as well. This can't be undone.

If it stops or fails, run the same command again.
