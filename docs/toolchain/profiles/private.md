# private

`private` runs an ssh server for your account on your Mac, which only answers on one address: your Mac's Tailscale address, unless you set another. Take it to log in to your Mac from your other machines; on a server it does nothing, and a server always has it, as it is on your tailnet from its first start.

## Tools

None: it brings no package, and runs the ssh server that comes with macOS.

## Logging in

```sh
ssh -p 2222 <you>@<your Mac's Tailscale name or address>
```

Put the public key of the machine you log in from in `~/.ssh/authorized_keys` on the Mac. That file is yours.

| You can | You can't |
|---|---|
| log in with a key, as your own account | use a password, or log in as another account or root |
| forward a port to a service on the Mac itself | forward to anywhere else, unless `forwards` lists it |
| copy a file with `scp -O` | use `sftp`, or `scp` without `-O`: no SFTP is set up |
| | forward your ssh agent, X11, a socket or a tunnel |

A login gets the toolchain's programs on its `PATH`, then `~/.local/bin`, Homebrew and macOS's.

## Settings

Three settings of [your Mac's lists file](../mac.md) change it:

| Field | Without it |
|---|---|
| `address` | your Mac's Tailscale address |
| `port` | 2222 |
| `forwards` | no more places to forward to than the Mac itself |

Home Manager writes these, and they are read-only:

| File | What it is |
|---|---|
| `~/.config/drydock/sshd_config` | the ssh server's settings |
| launchd agent `drydock-sshd` | starts the server when you log in to the Mac, and starts it again if it stops |
| launchd agent `drydock-sshd-log-trim` | every day at 04:00, moves the log to `sshd.log.1` and starts an empty one |

The folder `~/.local/state/drydock/sshd/` holds the server's host key, made once, and its log, `sshd.log`.

## Your own settings

The three fields above. The ssh server's file takes no lines of yours.

## On a Mac and on a server

It does all of the above on a Mac, and nothing on a server.

## Left out

- macOS's own Remote Login: this server is apart from it, and doesn't turn it on or off.
- Access from outside your tailnet, unless you set an `address` that is reachable from there.
- Anything while nobody is logged in to the Mac.

## Versions

The ssh server is macOS's own, and moves with macOS. `ssh -V` shows it.
