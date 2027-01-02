# Update a server

1. For the newest drydock on the server, run `drydock update` on your Mac first.
2. In the Cloud tab, with the mark on the server, press `u`.
3. Read the plan, and press `y` to do it.

This updates everything on it: drydock's own program, Ubuntu's packages, Tailscale and the [toolchain](../toolchain.md).

- Nothing restarts unless the plan says so. If Ubuntu's updates need a restart, drydock tells you, and you [do it](restart.md) when it suits you.
- If your connection drops or something fails, press `u` on the server again.
- A row marked `by hand` is something drydock can't do for you. It says what to do.

## With the command

```sh
drydock server update test1
```
