# What is kept and deleted

| You run | The volume | `/data/<app>` |
|---|---|---|
| `app remove` | stays | stays |
| `app remove --purge` | stays | deleted |
| `server destroy` | stays, free | stays on the volume |
| `server destroy --purge` | deleted | deleted with it |
| `storage move` | the old one stays, free | moves to the new volume; a copy stays on the old one |
| `storage destroy` | deleted | deleted with it |

A destroyed server's volume stays in your account, free. Put it on another server with `storage attach`, or `server new --storage <name>`.

`server destroy --purge` and `storage destroy` ask you to type the volume's name. `--yes` doesn't answer that, so they need a terminal.

`app remove --purge` deletes `/data/<app>` only if `/data` is mounted from that volume's disk. If it isn't, the purge fails and says so. Fix that and run the purge again.
