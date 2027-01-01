# Move a server to another volume

```sh
drydock storage new bigger 100
drydock storage move data bigger
```

On the screen, `m` on the volume of a server does the same, and offers the free volumes of its region.

The new volume has to be new, empty, in the server's region and large enough. **One that was used before is refused**, so a move back to the old volume isn't possible: make another new one.

What happens, in one plan with one yes:

1. The server gets the current drydock's setup, and says whether the new volume has room.
2. The new volume is attached beside the old one.
3. The server copies `/data` while the apps run. The run shows how far it is.
4. **The apps are stopped.** The server copies what changed since, compares both volumes by content, puts the new one at `/data` and starts the apps.
5. The old volume is taken off the server, while it runs, and recorded as free.

The server does steps 3 and 4 by itself, so it doesn't matter if your connection drops or your Mac sleeps. If a run is cut off anywhere, run the same command again: it finishes the move. Until then, commands that change the server or its volume either work on the right volume or stop and name the command that finishes the move.

**How long the apps are down.** From the stop to the end of step 4. For the comparison, all the data on both volumes is read, because a file can change without a new time or size. So the more data, the longer, however little had changed.

**How the apps end and which come back.** drydock stops each app's systemd user manager and starts it again, and starts or stops no container itself. Each app has up to 5 minutes [to end](../apps.md#how-long-the-app-has-to-end). What starts with the server runs again. A container that no unit starts, for example one from `podman-compose up -d`, gets its own stop signal and stop time too, but stays stopped. The end of the run names each one, also when the move gave up after it had stopped the apps.

While the apps are stopped, a login to an app works, but `systemctl --user` doesn't, and `/data` can't be written to. A deploy that runs then fails. Run it again after the move.

**The old volume** keeps its data as it was at the switch. It goes on costing money until you delete it with `drydock storage destroy <old>`, which only you do.

**When a move gives up,** the apps run on the old volume as before, and the run says why. Mostly you put that right and run the same command again. If the new volume itself is refused, because it isn't empty or is too small, it stays attached and no move can use it. To get rid of it:

1. Take it off the server in Vultr's console. We haven't seen whether that restarts the server.
2. Run `drydock storage destroy <new>`.
3. Make another one with `drydock storage new`.

**A Mac with drydock 0.8.0** doesn't know about moves. It does no harm, but use the current one on every Mac:

- During a move, its changes to the server work on the old volume until the apps are stopped, or are refused. From then until the move has ended, the server refuses them. Its `server destroy` stops while two volumes are on the server.
- After the move, it works with the new volume. Only if `/data` isn't mounted does it refuse to mount it, with `/data on the root disk is not empty`. `drydock server update <server>` from a current drydock mounts it.
- A volume that 0.8.0 freed isn't recorded as used before. A move to it is refused only once it is attached.
