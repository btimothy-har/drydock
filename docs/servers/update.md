# Update a server

Brings a whole server up to date, in one plan with one yes. On the screen, `u` on a server does the same.

```sh
drydock server update <name>
```

| Part | What happens |
|---|---|
| drydock's own program and setup on the server | the current `drydock-server` is installed, and what differs in drydock's setup is put right |
| the login key of an app that drydock 0.7.0 or older added | replaced with one your own ssh is offered, once: see [an app from an older drydock](../apps/log-in-and-deploy.md#an-app-from-an-older-drydock) |
| Ubuntu's packages | every package with a newer version is updated. No package is removed, no settings file you or drydock changed is replaced, and no question is asked. Ubuntu's release stays the same |
| Tailscale | moves to the version drydock pins, which is at least 5 days old. A newer one on the server is left as it is |
| the toolchain | switched as [`drydock toolchain <name>`](../toolchain.md) does, with the profiles and packages it has |
| the recipe | what differs in the machine's settings at Vultr, or in its join key, is changed in place |

The plan names each package with its version now and its next one, and shows a part of the server or the recipe only when something in it differs. When nothing is to be changed, it says `nothing to change` and asks nothing.

**While it runs.** The server updates its packages and Tailscale by itself, so it doesn't matter if your connection drops, and it will drop for a moment when Tailscale changes. The server keeps the new Tailscale only once drydock has logged in again, which it does by itself. If nobody logs in within 10 minutes, the server puts the old version back. If drydock was cut off, run the same command again: it follows the update that is under way.

**A part that fails** doesn't keep the others from running. The run then ends as `failed` and says why.

**What it leaves to you** is a row marked `by hand`, which the run repeats at its end:

- a recipe that would replace the machine. To have it, run `drydock server destroy`, then `drydock server new`
- a package that keeps Ubuntu's packages from being updated. The row names it and says what to do. If what it depends on can't be installed, Ubuntu's own daily security updates install nothing either
- a toolchain that can't be planned, for example because the server's lists can't be read. The row says why
- the server itself, when it doesn't answer and something differs at Vultr: only that is changed. When nothing differs there, the command stops
- an app's address that differs. If a change of the app's addresses was cut off, run that change again: an add would turn on again what it turned off. Else run the app's add or remove again

A server never restarts for Ubuntu's packages or Tailscale. If one is needed, the run says so at its end: see [server restart](restart.md). When a machine setting at Vultr changes, Vultr may restart the machine, and the plan says so.

It stops without changing anything if 1Password holds no server of that name (`server new` makes it) or one that isn't finished (run the same `server new` again).
