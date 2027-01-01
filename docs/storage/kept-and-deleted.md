# What is kept and deleted

| You run | The volume | `/data/<app>` |
|---|---|---|
| `app remove` | stays | stays |
| `app remove --purge` | stays | deleted |
| `server destroy` | stays, free | stays on the volume |
| `server destroy --purge` | deleted | deleted with it |
| `storage move` | the old one stays, free | moves to the new volume; a copy stays on the old one |
| `storage destroy` | deleted | deleted with it |

More in [remove an app](../apps/remove.md), [destroy a server](../servers/destroy.md), [move a server to another volume](move.md) and [volumes](volumes.md).
