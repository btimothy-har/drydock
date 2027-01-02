# Storage

A volume is a disk at Vultr for your apps' data. It stays when the server is destroyed, and can go to another one. On a server with a volume, each app has a folder `/data/<app>` that no other app can read.

A server holds one volume. Without one there is no `/data`, and everything the apps keep goes with the server.

- [Volumes](storage/volumes.md): make, attach, grow or delete one
- [Move a server to another volume](storage/move.md): for a smaller one or another kind

## What is kept and deleted

| You | The volume | `/data/<app>` |
|---|---|---|
| remove an app | stays | stays |
| remove an app and its data | stays | **deleted** |
| destroy a server | stays | stays |
| destroy a server and its volume | **deleted** | **deleted** |
| move a server to another volume | the old one stays | moves to the new volume, and a copy stays on the old one |
| delete a volume | **deleted** | **deleted** |

A volume that stays goes on costing money, on a server or not.
