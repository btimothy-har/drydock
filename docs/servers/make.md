# Make a server

Makes a server.

```sh
drydock server new test1 --region sgp --size vc2-1c-2gb
```

It creates the machine at Vultr, on your private network only, waits for it to join your tailnet, installs drydock's server program on it, gives its `admin` account a [toolchain](../toolchain.md) and records the server in 1Password. Region and size default to the ones in your `settings` item. When it's done, log in with `ssh admin@test1`.

If a run stops, fails or is cut off before it's done, run the same command again, with the same flags. It won't make a second machine: it finishes the server. Once a server is made, `server new` refuses its name and changes nothing: bring it up to date with `drydock server update <name>`, change its toolchain with `drydock toolchain <name>`, or run `drydock server destroy <name>` to start over. A name you destroyed makes a new server, with nothing of the old one.

Every new server's toolchain has the profiles `base` and `private`. `--profile` and `--package` add more:

```sh
drydock server new test1 --profile development --profile desk --package sqlite
```

`--storage` gives the server a volume:

```sh
drydock server new test1 --storage 50            # a new 50 GB volume, called test1-data
drydock server new test1 --storage 50 --standard # the same, of the standard kind
drydock server new test1 --storage data          # the free volume called data
```

A new volume is made in your default region (the one in your `settings` item), so the server has to be in that region too. drydock attaches the volume once the server is installed, and the server mounts it at `/data`. It stops without changing anything if no volume has that name, if the volume is in another region than the server, or if you ask for a size and kind that don't match a volume that already exists. More in [storage](../storage/volumes.md).

## The server program

Each server runs a small program, `drydock-server`. drydock installs it on a new server, and again when an app command finds the server doesn't have this version.

- If you installed a release, as in [install](../setup/install.md#install), the server downloads the program for its CPU from `https://github.com/btimothy-har/drydock/releases/download/v<version>/`, checks it against a hash built into drydock, and keeps it. There is no build.
- If you built drydock from a clone, the server builds the program. It takes several minutes on a small server. The build needs at least 700 MB of free memory and 4 GB free in `/nix`, and stops with a message if the server has less.

How the release is made is in [AGENTS.md](https://github.com/btimothy-har/drydock/blob/main/AGENTS.md#release-builds).
