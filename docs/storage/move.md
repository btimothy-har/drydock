# Move a server to another volume

Moves everything in `/data` to a new volume, for one that is smaller or of another kind. If you only need more room, [grow the volume](volumes.md) you have: that takes no app down.

Here the volume `data` of 200 GB gives way to one of 50 GB:

```sh
drydock storage new data-2 50
drydock storage move data data-2
```

Or press `m` on the volume in the Cloud tab, and choose the new one.

The new volume needs a name of its own, room for the data, and the same region as the server. It has to be new: one that was used before is refused, so you can't move back to the old one.

## What happens to your apps

They run on while most of the data is copied. Then **all apps on the server go down** until the rest is copied and both volumes are compared. The more data there is, the longer that takes, even if little has changed.

- Afterwards, whatever starts with the server runs again. **A container that no unit starts stays down.** The run names each one at its end.
- A deploy fails while the apps are down. Run it again after the move.

Your connection may drop and your Mac may sleep: the server goes on by itself.

## The old volume

It is taken off the server and keeps the data as it was. **It goes on costing money** until you delete it:

```sh
drydock storage destroy data
```

## When it goes wrong

- **The run was cut off or failed:** run the same `storage move` again. It finishes the move, or says what to put right first. If the move gave up, your apps are on the old volume as before.
- **The run says that no move can use the new volume,** mostly because it isn't empty: it is still attached to the server. Take it off in Vultr's console (that may restart the server), delete it with `drydock storage destroy data-2`, and make another one.
