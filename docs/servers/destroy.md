# Destroy a server

Removes a server.

```sh
drydock server destroy <name>
```

It takes down the server's apps (their Services and Cloudflare entries), removes the machine from Vultr and Tailscale, and deletes the apps' login keys and the server's item in 1Password. You type the server's name to confirm.

If its apps have [secrets](../secrets.md), see [what stays of them](../secrets/cleanup.md).

A volume on the server is unmounted first and then kept. For that the apps are stopped, each with up to 5 minutes [to end](../apps.md#how-long-the-app-has-to-end). It stays in your account, free, and `drydock storage attach` can put it on another server. With `--purge` the volume is deleted too, and drydock asks you to type the volume's name as well. `--yes` doesn't answer that question, so it needs a terminal.

It stops without changing anything if the server has a public app and Cloudflare isn't set up, doesn't answer or refuses the token. If drydock can't tell which Tailscale machine is the server's, it leaves it and tells you to remove it in Tailscale's console.
