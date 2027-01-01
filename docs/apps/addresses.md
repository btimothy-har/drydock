# Addresses

## Add an app

Adds an app to a server.

```sh
drydock app add test1 web --private
drydock app add test1 blog --public example.com
```

What the app has to do to run there is in [apps](../apps.md).

Give `--private`, `--public` or both. `--private` makes the address `<app>.<your tailnet>`, served over https and reachable only on your tailnet. `--public example.com` makes `<app>.example.com` through a Cloudflare Tunnel. The domain must be one your Cloudflare token can see. Without `--port`, drydock picks a free port on the server, from 10000 to 19999.

It makes the app's login key (an item in 1Password), makes the addresses, runs the app on the server, and waits up to five minutes for a private name to answer. You then log in to it with `ssh app-<app>@<server>`: see [logging in to an app](log-in-and-deploy.md).

If your tailnet's policy doesn't approve the host automatically, approve it in Tailscale. The plan says so, and the wait fails until you do. Then run the same command again. If the name still doesn't answer after five minutes, drydock tells you the likely cause: the host isn't approved, or your policy has no grant from your Mac to the apps' tag.

It stops without changing anything if:

- an app or a [service](#services-of-an-app) of any server has the name
- a Tailscale Service or DNS record with that name already exists in your accounts and drydock didn't make it
- OpenTofu's plan would change more than the addresses: `drydock server update <server>` shows that change and, when it is in place, makes it
- you gave `--public` and Cloudflare isn't set up, doesn't answer or refuses the token, or the host isn't `<app>.<one of your token's domains>`

An app that is on the server already keeps the addresses it has: to change them, see [app address](#change-an-apps-addresses). Its port changes only when you remove it first.

## Change an app's addresses

Changes the addresses of an app that stays on its server: private, public, both, or another domain.

On the screen, press Enter on the app's row of the Cloud tab, then `a`. Private and Public are set as the app has them. Tab goes to the next one, Space turns it on or off, and the arrows pick the domain. Enter shows the plan, and `y` runs it.

The command does the same. Give it every address the app is to have, for one you leave out is turned off:

```sh
drydock app address test1 web --private
drydock app address test1 web --private --public example.com
```

- **With Public on, anyone on the Internet can reach the app at that address.** drydock puts no login in front of it. The plan says who can reach the app after the change, and which address stops working.
- The app keeps running. Its port, home, data, login key and [secrets](../secrets.md) stay as they are, and so do the addresses of the other apps.
- At least one address stays on. To take the app off the server, use [`drydock app remove`](remove.md).
- For another domain, the old address goes down before the new one is made, so neither answers for a moment.

If the change is cut off or fails, run it again, or press `r` on the screen: it finishes what is left. Until then drydock still shows an address that was to go, even if it is down already. An add or a change of another app doesn't bring a public address back that is down: its plan names that address and says what to run.

It stops without changing anything for the same reasons as [`app add`](#add-an-app), and while the server's data [moves to another volume](../storage/move.md).

## Services of an app

An app made of several parts that people open separately, such as a web page and an admin page, has one address for each. The app keeps its own, and each further one is a **service** of the app.

You give the service a name, and its address follows from it: the service `admin` of the app `web` is `web-admin.<your tailnet>`, and with Public on `web-admin.example.com`. The whole name, `web-admin`, has at most 31 characters. Each service has its own port, its own Private and Public, and its own domain.

It stays one app: one account, one login key, one `/data/<app>` and one set of [secrets](../secrets.md).

On the screen, press Enter on the app's row of the Cloud tab, then `a`. The page lists the app's address and its services, each with its port.

- `n` adds a service. A free port is filled in. Type another to use that one: services of one app may share a port, with each other and with the app. Two apps can't.
- `x` marks the service for removal, and takes the mark off again.
- Enter shows one plan for all the changes, and `y` runs it.

The page also shows the line for the compose file, for the address the mark is on. A whole file is in [run an app](run.md#a-compose-file).

The command changes one service at a time and leaves the app's other addresses alone:

```sh
drydock app address test1 web --service admin --private
drydock app address test1 web --service admin --remove
```

- **The app keeps running** while services come and go. What listens on a service's port is up to you: drydock only leads the address there.
- **Each private address may need its own approval** in Tailscale, as with [an app](#add-an-app). The plan names each one.
- **A service's port stays as it is.** For another one, remove the service and add it again.
- If one program serves several addresses at one port, it can tell them apart by the host name of the request.

**Every Mac needs drydock 0.11 once the vault holds a service.** The plan for the first one says so. An older drydock can't read the vault any more then, and says that a server's item "cannot be read: its fields do not make a server record". Run `drydock update` on that Mac: it works all the same.
