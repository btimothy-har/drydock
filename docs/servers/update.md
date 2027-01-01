# Update a server

```sh
drydock server update test1
```

Or press `u` on the server.

This updates everything on it: drydock's own program, Ubuntu's packages, Tailscale and the [toolchain](../toolchain.md). You see the plan first. For the newest drydock there, run `drydock update` on your Mac before.

- Nothing restarts unless the plan says so. If Ubuntu's updates need a restart, drydock tells you, and you [do it](restart.md) when it suits you.
- If your connection drops or something fails, run the same command again.
- A row marked `by hand` is something drydock can't do for you. It says what to do.
