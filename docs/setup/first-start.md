# First start

1. Run `drydock` with no arguments. It needs a terminal of at least 80 by 24 characters. If the vault has no operator item, it says `Not set up in vault "drydock". Paste the values below.`
2. Fill in the Vultr API key, the name of the Vultr private network, the Tailscale client id and secret, and, if you have one, the Cloudflare token.
3. Press Ctrl-s. drydock checks the values against Vultr and Tailscale (and Cloudflare, if you gave a token), read-only. It writes nothing unless every check passes.
4. It then writes to the vault, in this order: the settings, an SSH Key item `admin key` (an ed25519 key that 1Password makes; one that is already there is kept), the `cloudflare` item if you gave a token, and last the `operator` item, which holds the credentials.

The settings item holds your defaults: region `sgp` and size `vc2-1c-2gb`. Change them in 1Password. New volumes are made in the default region.

If the first start stops before the last write, run `drydock` again to finish it.

## The SSH agent file

After the first start, and each time drydock opens while 1Password's SSH agent file lacks the vault, the screen offers to add it. The file is `~/.config/1Password/ssh/agent.toml`. Once it's added, your own `ssh admin@<server>.<tailnet>` is offered the admin key, and `ssh app-<app>@<server>` the app's. drydock's own logins use an ssh-agent of their own and don't need it.

- If the file is missing or empty, drydock writes it with the `Private` vault listed as well as yours.
- Nothing is written until you press `y`.
