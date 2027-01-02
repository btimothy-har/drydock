# Move a server to another volume

Moves everything in `/data` to a new volume, for one that is smaller or of another kind. If you only need more room, [grow the volume](volumes.md) you have: that takes no app down.

1. In the Cloud tab, with the mark on a volume, press `n` and [make the new one](volumes.md). It needs a name of its own and room for the data.
2. Move the mark to the volume the server has now, and press `m`. Choose the new one with the arrows.

   ![The form "move volume": From data, 200 GB, on test1, To data-2, 50 GB, free](../pictures/move-volume.svg)
3. Press Enter for the plan, and `y` to do it.

You can't move back to the old volume, as one that was used before is refused.

## What happens to your apps

They run on while most of the data is copied. Then **all apps on the server go down** until the rest is copied and both volumes are compared. The more data there is, the longer that takes, even if little has changed.

- Afterwards, whatever starts with the server runs again. **A container that no unit starts stays down.** The run names each one at its end.
- A deploy fails while the apps are down. Run it again after the move.

Your connection may drop and your Mac may sleep: the server goes on by itself.

## The old volume

It is taken off the server and keeps the data as it was. **It goes on costing money** until you delete it: press `D` on it in the Cloud tab.

## When it goes wrong

- **The run was cut off or failed:** press `r`, or start the same move again. It finishes the move, or says what to put right first. If the move gave up, your apps are on the old volume as before.
- **The run says that no move can use the new volume,** mostly because it isn't empty: it is still attached to the server. Take it off in Vultr's console (that may restart the server), delete it with `drydock storage destroy data-2`, as `D` doesn't work on it, and make another one.

## With the command

```sh
drydock storage new data-2 50
drydock storage move data data-2
```
