# Addresses

An app has an address on your tailnet, on the Internet, or both:

- **Private:** `https://web.<your tailnet>`, for the devices your tailnet's policy lets in.
- **Public:** `https://web.example.com`. **Anyone on the Internet can reach it,** and drydock puts no login in front of it. It needs [Cloudflare](../setup/accounts.md#cloudflare), and a domain you have there.

The name in front is always the app's. You can't choose another.

## Add an app

1. In the Cloud tab, with the mark on the server, press `a`.
2. Type the app's name, and choose its addresses. Private is on at first, and Public is off.

   ![The form "add app" for test1: App name web, a port, Private on with an address on the tailnet, and Public on with web.example.com, the first of 2 domains](../pictures/new-app.svg)

   The port is a free one. Keep it, or type your own. Your app has to listen on it.
3. Press Enter for the plan, and `y` to do it.

If the plan says to approve the address in Tailscale, do that while the run waits for it.

Next: [give the app its secrets](../secrets/give.md) if it has any, or [log in](log-in-and-deploy.md) and [run it](run.md).

## Change an app's addresses

In the Cloud tab, press Enter with the mark on the app, then `a`. Here `web` also has a [service](#services-of-an-app), `admin`:

![The addresses of web on test1: web with Private and Public on, and its service admin with Private on and Public off](../pictures/app-addresses.svg)

Turn the addresses on or off, and press Enter for the plan. The app keeps running. One address has to stay on: to take the app down, [remove it](remove.md).

## Services of an app

If people open several parts of one app, such as a web page and an admin page, each further part is a **service** with its own port and address. The service `admin` of the app `web` gets `web-admin.<your tailnet>`, `web-admin.example.com`, or both. It shares the app's account, data and secrets.

On the page of the app's addresses, `n` adds a service: type its name and choose its addresses. With the mark on a service, `x` removes it. Then press Enter for the plan. See [a compose file](run.md#a-compose-file) with two addresses.

## When it goes wrong

- **The address doesn't answer:** mostly it isn't approved in Tailscale, or your tailnet's policy doesn't let your Mac reach `tag:drydock-app` on port 443. Also look whether MagicDNS and HTTPS certificates are on, under DNS in Tailscale's admin console.
- **The run stopped or failed:** press `r`, or make the same change again.

## With the command

```sh
drydock app add test1 web --private
drydock app address test1 web --private --public example.com
drydock app address test1 web --service admin --private
drydock app address test1 web --service admin --remove
```

- `app add` takes `--private`, `--public <domain>` or both, and `--port 18080` for a port of your own.
- `app address` takes every address the app is to have: **one you leave out is turned off.** With `--service`, the app's other addresses stay as they are.
