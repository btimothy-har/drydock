# Addresses

An app has an address on your tailnet, on the Internet, or both:

- **Private:** `https://web.<your tailnet>`, for the devices your tailnet's policy lets in.
- **Public:** `https://web.example.com`. **Anyone on the Internet can reach it,** and drydock puts no login in front of it. It needs [Cloudflare](../setup/accounts.md#cloudflare), and a domain you have there.

The name in front is always the app's. You can't choose another.

## Add an app

```sh
drydock app add test1 web --private
drydock app add test1 blog --public example.com
```

Or press `a` on the server in the Cloud tab.

Give `--private`, `--public <domain>` or both. drydock picks a free port for the app, which `drydock list` shows. To choose it yourself, add `--port 18080`.

If the plan says to approve the address in Tailscale, do that while the run waits for it.

Next: [give the app its secrets](../secrets/give.md) if it has any, or [log in](log-in-and-deploy.md) and [run it](run.md).

## Change an app's addresses

On the screen, press Enter on the app, then `a`. Space turns an address on or off, and the arrows pick the domain. Enter shows the plan.

With the command, name every address the app is to have. **One you leave out is turned off:**

```sh
drydock app address test1 web --private --public example.com
```

The app keeps running. One address has to stay on: to take the app down, [remove it](remove.md).

## Services of an app

If people open several parts of one app, such as a web page and an admin page, each further part is a **service** with its own port and address. The service `admin` of the app `web` gets `web-admin.<your tailnet>`, `web-admin.example.com`, or both. It shares the app's account, data and secrets.

On the same page of the screen, `n` adds a service and `x` removes one. Or:

```sh
drydock app address test1 web --service admin --private
drydock app address test1 web --service admin --remove
```

The app's other addresses stay as they are. See [a compose file](run.md#a-compose-file) with two addresses.

## When it goes wrong

- **The address doesn't answer:** mostly it isn't approved in Tailscale, or your tailnet's policy doesn't let your Mac reach `tag:drydock-app` on port 443. Also look whether MagicDNS and HTTPS certificates are on, under DNS in Tailscale's admin console.
- **The run stopped or failed:** run the same command again, or press `r` on the screen.
