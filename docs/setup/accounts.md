# Accounts

## 1Password

1. Install the app and its command-line client, and sign in. To give apps [secrets](../secrets.md), the client must be 2.43.0 or newer.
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
   - Services: make an app's private addresses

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

A new server joins with the tag `tag:drydock-server`, and the Tailscale Service of a private address carries `tag:drydock-app`. The first start writes both tags into the settings item. About the policy:

- Without the server tag as an owner of the app tag, Tailscale refuses to make the Tailscale Service: "requested tags ... are invalid or not permitted (400)".
- drydock doesn't read your policy, so an add's plan always says to approve the private address in Tailscale if required. Without `autoApprovers` you do have to, and the add's wait for the name fails until you do. Approve it, then run the same command again.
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
