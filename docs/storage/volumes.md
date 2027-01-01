# Volumes

To make a server and its volume together, use [`server new --storage`](../servers/make.md).

| To | Command | In the Cloud tab |
|---|---|---|
| see your volumes | `drydock storage list` | |
| see how full it is | `ssh admin@test1 df -h /data` | |
| make one of 50 GB | `drydock storage new data 50` | `n` on a volume |
| put it on a server, at `/data` | `drydock storage attach data test1` | `a` |
| make it 100 GB | `drydock storage grow data 100` | `g` |
| delete it | `drydock storage destroy data` | `D` |

- **A new volume costs money** until you delete it. Add `--standard` for the cheaper, slower kind.
- It's made in your [default region](../setup/first-start.md#region-and-size), and only a server there can have it.
- **Attach** keeps what is on the volume, and formats only an empty one.
- **Grow** takes the new size in all, at least 5 GB more than now. The apps keep running. A volume never gets smaller or changes its kind: [move to another one](move.md) for that.
- **Delete** removes the volume **and all data on it**, for good. You type its name to confirm. It has to be free first, which it is once its server is destroyed or has moved to another volume.

If one stops or fails, run the same command again.
