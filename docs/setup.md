# Setup

Do these once, in this order:

1. [1Password](#1password)
2. [Vultr](#vultr)
3. [Tailscale](#tailscale)
4. [Cloudflare](#cloudflare), for public apps
5. [OpenTofu](#opentofu)
6. [The first start](#first-start)

## 1Password

1. Install the app and its command-line client, and sign in. To give apps [secrets](secrets.md), the client must be 2.43.0 or newer.
2. Make the vault. Name it `drydock`, or set `DRYDOCK_VAULT` to another name.

You don't need to run `op signin` yourself. When `op` says that nobody is signed in, drydock runs it and then goes on where it was, on the screen and in a command:

- With the app's command-line integration on (Settings › Developer in the 1Password app), the approval is the app's own: Touch ID or its question.
- What `op signin` asks in the terminal, such as which account, you answer there. The screen steps aside for it and comes back.
- A command without a terminal can't be asked anything. drydock gives up after a minute instead of waiting.
- If the sign-in doesn't work, drydock tries it only once. The screen leaves what `op signin` said on the terminal until you press Enter, then says what to check. Press `r` there, or run the command again.
- No window of the 1Password app? Turn on its integration and restart the app. On macOS 27, also turn on "Data shared by 1Password" for your terminal in System Settings › Privacy & Security › Files & Folders, and reopen the terminal. If `op signin` fails in a new terminal window too, it isn't drydock. [1Password's page](https://www.1password.dev/cli/app-integration) has more.

If you have several 1Password accounts, set `OP_ACCOUNT` in your shell. drydock waits while 1Password approves your Mac.

## Vultr

1. Make an API key. Its access control must allow your Mac's IP address.
2. Make a private network. drydock finds it by its description.

"Ubuntu 26.04 LTS x64" must also be in Vultr's list. The first start checks all three. Volumes use the same key and account.

## Tailscale

1. Make an OAuth client and keep its id and secret. Give it these scopes, each read and write:

   - Devices Core: read the tailnet, and remove a machine when you destroy a server
   - Auth Keys: make the one-time key a new server joins with
   - Services: make an app's private name

2. Make sure the tailnet has at least one machine on it, because the first start reads the tailnet's name from a device name.
3. Put your Mac on the tailnet and sign in to Tailscale. Every login goes to `admin@<server>.<tailnet>`, and a new server has no public address.
4. Add this to the tailnet's policy:

   ```json
   "tagOwners": {
     "tag:drydock-server": ["autogroup:admin"],
     "tag:drydock-app": ["autogroup:admin", "tag:drydock-server"]
   },
   "autoApprovers": {
     "services": {"tag:drydock-app": ["tag:drydock-server"]}
   }
   ```

A new server joins with the tag `tag:drydock-server`, and a private app's Service carries `tag:drydock-app`. The first start writes both tags into the settings item. About the policy:

- Without the server tag as an owner of the app tag, Tailscale won't make a Service: "requested tags ... are invalid or not permitted (400)".
- drydock doesn't read your policy, so an add's plan always says to approve the Service in Tailscale if required. Without `autoApprovers` you do have to, and the add's wait for the name fails until you do. Approve it, then run the same command again.
- The policy must let your Mac reach `tag:drydock-app` on port 443. If it doesn't, the wait fails and says that usually the policy has no grant from your Mac to the apps' tag.
- The first request to a new private name waits for its certificate, for tens of seconds.

A policy narrower than this has not been tried.

## Cloudflare

You only need this for public apps.

1. Make an API token for your domains with these permissions: Account · Cloudflare Tunnel · Edit, Zone · Zone · Read, and Zone · DNS · Edit. They are the ones tried and found enough to make a public app. All the domains the token sees must be in one Cloudflare account.
2. Give drydock the token at the first start, or later with Enter on the Cloudflare row of the screen's Cloud tab.

drydock asks Cloudflare for the domains when it needs them, and uses every domain the token can see.

- The token is kept in the 1Password item `cloudflare`, in the field `cloudflare api token`. The domains are not kept anywhere: drydock holds Cloudflare's answer in memory for five minutes, and Enter or `r` on the Cloudflare row always asks again.
- Until the item exists, you can't make an app public.
- Reading the domains needs only Zone Read, so a token without the other two permissions passes the first start's check and fails at your first public add.
- To change the token, delete the item in 1Password, then press Enter on the Cloudflare row.
- An add with `--public`, a remove of a public app and a destroy of a server with a public app all stop, with nothing changed, when Cloudflare doesn't answer or refuses the token. A private add through the command doesn't ask Cloudflare. The screen's add form does ask for the domains as it opens, but a private add is never held up by it.

## OpenTofu

`tofu` must be on your `PATH`, or `DRYDOCK_TOFU` must say where it is. The first start and every plan check this first, and stop with:

> OpenTofu is not installed: drydock needs the program "tofu" on its PATH (https://opentofu.org/docs/intro/install/); or set DRYDOCK_TOFU to where it is

## First start

1. Run `drydock` with no arguments. It needs a terminal of at least 80 by 24 characters. If the vault has no operator item, it says `Not set up in vault "drydock". Paste the values below.`
2. Fill in the Vultr API key, the name of the Vultr private network, the Tailscale client id and secret, and, if you have one, the Cloudflare token.
3. Press Ctrl-s. drydock checks the values against Vultr and Tailscale (and Cloudflare, if you gave a token), read-only. It writes nothing unless every check passes.
4. It then writes to the vault, in this order: the settings, an SSH Key item `admin key` (an ed25519 key that 1Password makes; one that is already there is kept), the `cloudflare` item if you gave a token, and last the `operator` item, which holds the credentials.

The settings item holds your defaults: region `sgp` and size `vc2-1c-2gb`. Change them in 1Password. New volumes are made in the default region.

If the first start stops before the last write, run `drydock` again to finish it.

## The server program

Each server runs a small program, `drydock-server`. drydock installs it on a new server, and again when an app command finds the server doesn't have this version.

- If you installed a release, as in the README, the server downloads the program for its CPU from `https://github.com/btimothy-har/drydock/releases/download/v<version>/`, checks it against a hash built into drydock, and keeps it. There is no build.
- If you built drydock from a clone, the server builds the program. It takes several minutes on a small server. The build needs at least 700 MB of free memory and 4 GB free in `/nix`, and stops with a message if the server has less.

How the release is made is in [AGENTS.md](../AGENTS.md#release-builds).

## The SSH agent file

After the first start, and each time drydock opens while 1Password's SSH agent file lacks the vault, the screen offers to add it. The file is `~/.config/1Password/ssh/agent.toml`. Once it's added, your own `ssh admin@<server>.<tailnet>` is offered the admin key, and `ssh app-<app>@<server>` the app's. drydock's own logins use an ssh-agent of their own and don't need it.

- If the file is missing or empty, drydock writes it with the `Private` vault listed as well as yours.
- Nothing is written until you press `y`.

## Environment variables

| Variable | Meaning |
|---|---|
| `DRYDOCK_VAULT` | the vault's name; `drydock` if not set |
| `OP_ACCOUNT` | which 1Password account to use |
| `DRYDOCK_TOFU` | where `tofu` is |
| `DRYDOCK_OP`, `DRYDOCK_SSH`, `DRYDOCK_SSH_AGENT`, `DRYDOCK_SSH_ADD`, `DRYDOCK_CURL`, `DRYDOCK_TAILSCALE`, `DRYDOCK_GIT`, `DRYDOCK_DATE`, `DRYDOCK_OPEN` | where each of these programs is, if it isn't on your `PATH` |
| `DRYDOCK_NIX` | the absolute path of `nix`, if it isn't at `/nix/var/nix/profiles/default/bin/nix` |
| `XDG_STATE_HOME` | where drydock's folder on your Mac is (an absolute path) |
| `XDG_CONFIG_HOME` | where the file of your Mac's toolchain lists is kept (an absolute path) |

## Where data lives

Nothing is kept in git. The vault holds:

- one `settings` item
- one `server <name>` item per server, with its record and its OpenTofu state
- one `login key <server> <app>` item per app, an SSH Key item that 1Password makes
- one `service account <server> <app>` item per app that has [secrets](secrets.md), with the token that reads its 1Password Environment. The secrets themselves are in the Environment, not in the vault
- one `volume <name>` item per volume, with its record and its OpenTofu state
- the `operator` and `admin key` items
- the `cloudflare` item, if you use public apps

On your Mac, drydock keeps a folder only you can read: `$XDG_STATE_HOME/drydock/`, or `~/.local/state/drydock/` if `XDG_STATE_HOME` isn't set to an absolute path. It holds:

- a lock that keeps two drydocks apart, the unpacked recipes (a server's and a volume's), which stay after a command, and your Mac's toolchain, if you use one
- while a command runs, the state of the server or volume it works on, in its own folder

That folder goes once 1Password holds the state inside it. If it holds a different state, it stays so you can look at it.

If you give your Mac a [toolchain](toolchain.md), its lists are kept in one file, `$XDG_CONFIG_HOME/drydock/toolchain.json`, or `~/.config/drydock/toolchain.json` if `XDG_CONFIG_HOME` isn't set to an absolute path. Nothing of your Mac is kept in the vault.

A server holds the service account tokens of its own apps, in files only drydock's account there can read, and the apps' secrets in memory: see [secrets](secrets.md).

A server's toolchain lists are kept on that server, in the `admin` account's `~/.config/drydock/toolchain.json`, not in its item: see [toolchain](toolchain.md#a-server).
