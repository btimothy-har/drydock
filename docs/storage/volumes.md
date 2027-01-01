# Volumes

To give a server a volume as you make it, use [`server new --storage`](../servers/make.md).

- **`new`** makes the volume at Vultr. It's `performance` unless you pass `--standard`. `drydock storage new data 50` makes a 50 GB volume called `data`. A name is lowercase letters, digits and dashes, starting with a letter, up to 32 characters.
- **`attach`** puts the volume on a server and mounts it at `/data`. If the disk is empty, drydock formats it first. If it holds data, drydock mounts it as it is, and never formats over data.
- **`grow`** makes the volume bigger. If it's attached, the server's filesystem grows in the same run.
- **`move`** moves everything on a server's volume to another one, which takes its place. See [moving a server's data](move.md).
- **`destroy`** deletes the volume and its data. It asks you to type the volume's name, and `--yes` doesn't answer that, so it needs a terminal. It stops if the volume is still on a server.
- **`list`** shows each volume and the server it's on, read from 1Password only. It takes no flags:

  ```
  data      50 GB  performance  test1
  spare    100 GB  standard     free
  ```

Limits:

- A volume is on one server at a time, and a server holds one volume. Destroying the server frees its volume, and so does a [move](move.md) of its data to another one.
- A volume and its server must be in the same region. A new volume is made in your default region (the one in your `settings` item), so the server has to be in that region too.
- A volume only grows, by at least 5 GB at a time, and its kind can't change. For a smaller one or another kind, make a new volume and move the data to it.
