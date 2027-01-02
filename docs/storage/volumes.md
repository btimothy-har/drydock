# Volumes

To make a server and its volume together, [choose a new volume in the server's form](../servers/make.md).

In the Cloud tab, move the mark to a volume, or to `No volumes yet.`, and press:

| Key | To |
|---|---|
| `n` | make a new volume |
| `a` | put this one on a server, at `/data` |
| `g` | make it larger |
| `m` | [move its server to another volume](move.md) |
| `D` | delete it |

Fill in the form, press Enter for the plan, and `y` to do it. This is the form of a new one:

![The form "new volume", filled in: Name data, Size 50 GB, Kind performance, Region sgp](../pictures/new-volume.svg)

- **A new volume costs money** until you delete it. The kind `standard` is cheaper and slower.
- **Region** starts as your [default](../setup/first-start.md#region-and-size), and you can type another. Only a server in that region can have the volume.
- **`a`** is there for a free volume, when you have a server without one. It keeps what is on the volume, and formats only an empty one.
- **`g`** takes the new size in all, at least 5 GB more than now. The apps keep running. A volume never gets smaller or changes its kind: [move to another one](move.md) for that.
- **`D`** deletes the volume **and all data on it**, for good. You type its name to confirm. It has to be free first, which it is once its server is destroyed or has moved to another volume.

If one stops or fails, press `r`.

To see how full a volume is, run `ssh admin@test1 df -h /data`.

## With the command

```sh
drydock storage list
drydock storage new data 50
drydock storage attach data test1
drydock storage grow data 100
drydock storage destroy data
```

`storage new` takes `--standard` for the cheaper kind, and `--region ewr` for another region than your default.
