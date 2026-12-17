# provision

OpenTofu and cloud-init for a new server's machine: a private-only Vultr instance on the existing network and a one-off Tailscale auth key, plus a Tailscale Service for each private app and a Cloudflare tunnel for the public ones. It creates the server and leaves it ready for `drydock apply`; it does not apply drydock and puts no 1Password token on the server.

`drydock` (the Mac program) runs this description for one server at a time, with its state in the server's state folder, `$XDG_STATE_HOME/drydock/servers/<server name>/`, and its credentials in the environment; the `tf` alias below is the by-hand way.

Nothing here names a real account, network, vault or host. You give those as variables and environment.

## What it creates

| Resource | Notes |
|---|---|
| `vultr_instance` | `vpc_only`, no public IP; backups off unless `backups_schedule` is set; `user_data` is `cloud-init.yaml.tftpl` |
| `tailscale_tailnet_key` | one use, pre-authorized, tagged, expires in an hour |
| `tailscale_service` | one per private app, named `svc:<private name>`, on `tcp:443`, tagged with the app tag; the apps come from the `apps` input that `drydock` renders into `TF_VAR_apps` (none by default). The provider cannot approve the Service's host: you do, by hand |
| `cloudflare_zero_trust_tunnel_cloudflared` and its `_config` | one remotely managed tunnel named for the server, and its ingress (one `http://127.0.0.1:<port>` route per public app, then a 404), only while some app has a `public` host; needs `cloudflare_account_id` |
| `cloudflare_dns_record` | one proxied CNAME to the tunnel for each public host, in the zone the app's `zone` names (the host must be that zone or under it; the zone is looked up, `data`) |

The existing network, the OS image and the Cloudflare zones are looked up (`data`), never managed. Outputs: `server_name`, `instance_id`, `private_ip`, and `tunnel_run_token` (sensitive; null with no public app).

`cloud-init.yaml.tftpl` does six things and nothing else: creates `admin` and `drydock`; installs the distribution packages and a host firewall (default deny, only the tailnet); installs Tailscale, holds it at its pin and joins with the one-off key; installs Nix; writes `/etc/drydock/host.env` and a minimal `local.nix` for `drydock`; stops. The Tailscale key is the only secret in `user_data`. It installs no Podman and sets no sysctl or AppArmor option, so the distribution's Podman stays an option. The server is entered as `admin` by key only: the template turns off SSH passwords and root login in cloud-init (`ssh_pwauth: false`, `disable_root: true`) and in sshd (a drop-in with `PermitRootLogin no` and `PasswordAuthentication no`), so a root password the provider generates works only at Vultr's console, and no SSH key is registered with Vultr. The firewall has no IPv6 or ICMP rule because nothing uses IPv6 on the private network; the default drop covers it.

## Pins

`pins.json` lists everything the recipe fetches from outside the machine: three provider plugins, the Tailscale package and the Nix installer, each with an exact version, the release date and where it was read. `main.tf` reads it, so it is part of the recipe `drydock` embeds, and a change takes effect after a rebuild. The plugin versions are also in `versions.tf`, and `.terraform.lock.hcl` holds their hashes. `check-pins.sh` fails when a pin is under 5 days old (the release day counts as ending at 23:59 UTC), has no valid date, or when a provider in `pins.json` is not pinned to that version in `versions.tf`. To move a pin, change `pins.json` (date from the vendor's release record), `versions.tf` and the lock (`tofu providers lock -platform=linux_amd64 -platform=linux_arm64 -platform=darwin_arm64 -platform=darwin_amd64`). The installer's hash is `sha256sum` of the versioned install script.
`check-pins.sh` also fails when `versions.tf` uses a provider that `pins.json` does not list. The Tailscale package is held (`apt-mark hold tailscale`), so `apt upgrade` never moves it past its pin. To move the pin on a running server, bump it in `pins.json` and then on the server run `sudo apt-get update && sudo apt-mark unhold tailscale && sudo apt-get install tailscale=<version>; sudo apt-mark hold tailscale` (the template only runs at first boot, and changes to `user_data` are ignored for an existing server).

## Checking it without an account

```
nix shell nixpkgs#opentofu nixpkgs#cloud-init nixpkgs#jq -c provision/check.sh
```

It validates the configuration, runs `tofu test` with every provider mocked, checks that the managed resources are exactly the six above, and checks the rendered cloud-init against its schema, for secrets, for Podman, for the firewall rule, for closed SSH passwords and root, for the Tailscale hold, and that the staged `local.nix` parses and gives `drydock` the `server` role. It needs `tofu`, `cloud-init`, `jq` and `nix-instantiate` on the PATH. cloud-init is Linux only in nixpkgs, and CI does not run this check: run it on Linux before changing the template. Nothing is created and no provider is called.

## What only you do

1. The credentials, as environment variables: the Vultr API key, the Tailscale OAuth client (scope `auth_keys` write, restricted to the shared tag), and the admin's SSH public key. Services and the tunnel need more than this: the OAuth client needs a scope for Services (the name is still to be confirmed against a real tailnet) and the app tag among its tags, and the tunnel needs a Cloudflare API token (tunnel, DNS and zone read) in `CLOUDFLARE_API_TOKEN`. `drydock` supplies these itself, so this by-hand route covers the machine only.
2. In the Tailscale console: the tag and its access rules. After the first boot, approve the host of each new Service by hand (the provider cannot). `apps` is set only by `drydock` (`TF_VAR_apps`), so a by-hand run defines no Service: define them in the console.
3. The values, in a `<label>.tfvars` of your own (ignored by git): `server_name`, `region`, `plan`, `os_name`, `network_description`, `tailscale_tag`; optionally `backups_schedule`, and (which `drydock` also supplies: `tailscale_app_tag` from its settings, `cloudflare_account_id` from the Cloudflare item). The admin's public key is not a value: set it as `TF_VAR_admin_ssh_public_key` in the environment.

## Running it

Run OpenTofu directly (`tofu`), with the credentials in the environment and nowhere else. Each server has its own state file, so name it on every command with `-state`: a plan against another server's state changes that server, and a command without `-state` writes a plain state into this folder.

```
export VULTR_API_KEY=... TAILSCALE_OAUTH_CLIENT_ID=... TAILSCALE_OAUTH_CLIENT_SECRET=... CLOUDFLARE_API_TOKEN=...
export TAILSCALE_TAILNET=-    # "-" is the tailnet of the OAuth client itself; or name it
export TF_VAR_admin_ssh_public_key="ssh-ed25519 ..."
state=${XDG_STATE_HOME:-$HOME/.local/state}/drydock/by-hand/<server name>
(umask 077; mkdir -p "$state")
cd provision
alias tf='nix shell nixpkgs#opentofu -c tofu'
tf init
tf plan -state="$state/terraform.tfstate" -var-file=<label>.tfvars
```

Read the plan, then `tf apply -state="$state/terraform.tfstate" -var-file=<label>.tfvars`. The state is plain and never committed. It lives only in that folder, `$XDG_STATE_HOME/drydock/by-hand/<server name>/`, which only you can enter, with the `terraform.tfstate.backup` that tofu leaves beside it; delete both once the state is stored in 1Password. Do not use `servers/<server name>/` of the same folder: `drydock` keeps a server's recovery material there and removes it after a plan. `provision/.gitignore` keeps every `*.tfstate*`, `*.tfplan`, `.terraform/` and `*.tfvars` out of git.

## Applying a server

`drydock` has no commands yet: the Mac side that reads a server's 1Password record and applies this recipe is being rebuilt. Until it is, the by-hand route above is the way to run this.

Known limits:

- **Apps on one server share the loopback address.** Each app has its own account and files, not its own network, so one app can reach the route port of another, and can listen on a port that is another app's route port. Do not run apps that must not see each other on one server.
- A private route's Service that was drained and whose clear then failed may stay drained if the same route is wanted again at the same port: the apply sees the port it expects and plans nothing. If it happens, clear it by hand (`sudo tailscale serve clear svc:<service>`).

## If the first boot fails

The Tailscale key is one use and expires after an hour, so rebuilding the instance needs a new one: `tf apply -state="$state/terraform.tfstate" -var-file=<label>.tfvars -replace=tailscale_tailnet_key.join -replace=vultr_instance.server`. The host firewall is only enabled once the server has joined the tailnet, so a failed join leaves it reachable on the private network; if it is not, use Vultr's console and `/var/log/cloud-init-output.log`. A change to `user_data` (a new pin, an edited template) is ignored for a server that exists, since cloud-init only reads it at first boot.

## What a real server must still prove

Seen on a real server up to its first boot: Vultr accepts the plan and the OS name, Tailscale accepts `--auth-key=file:`, and the pinned Tailscale and Nix versions install on the image and Tailscale is held. Still to prove on a real server: the firewall leaves the server reachable over the tailnet; the server has no global IPv6 address except on the Tailscale interface (`ip -6 addr show scope global` lists only `tailscale0`; a link-local `fe80::` address is expected on the others and is dropped), so nothing needs the IPv6 or ICMP rules the firewall lacks; sshd refuses passwords and root (`sshd -T | grep -E 'permitrootlogin|passwordauthentication'` shows `no`).
