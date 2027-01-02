# Accounts

What to make in each account before the [first start](first-start.md), which asks for the keys.

## 1Password

drydock keeps all its keys and records here.

1. Install the 1Password app and its [command line](https://www.1password.dev/cli/get-started), 2.43.0 or newer, and sign in.
2. In the app, turn on Settings › Developer › the integration with the command line. 1Password then asks for your approval when drydock needs it.
3. Make a vault called `drydock`. For another name, set `DRYDOCK_VAULT`.

If you have several 1Password accounts, set `OP_ACCOUNT` to the one to use.

**drydock can't sign in, or no window of 1Password comes up?** Restart the app. On macOS 27, also turn on "Data shared by 1Password" for your terminal in System Settings › Privacy & Security › Files & Folders, and open a new terminal. If `op signin` fails there too, see [1Password's page](https://www.1password.dev/cli/app-integration).

## Vultr

Your servers and volumes run here, and Vultr bills you for them.

1. Make an API key, and allow your Mac's IP address in its access control.
2. Make a private network **with a NAT gateway**. Your servers have no public address, and reach the Internet only through it. Vultr bills for the gateway. Each region you put servers in needs one, all with the same name.
   1. Go to **Network** › **VPC Networks** and click **Create VPC Network**.
   2. Under **VPC Connectivity**, choose **VPC Network with NAT Gateway**.
   3. Give it a **Name**, which drydock asks for, and choose the location: your default region.
   4. Check the monthly cost in the summary, click **Create VPC Network**, and wait until the gateway is **Active**.

## Tailscale

You reach your servers and private apps over your tailnet.

1. Install Tailscale on your Mac and sign in. Private apps are served over https, so [enable HTTPS](https://tailscale.com/kb/1153/enabling-https) in the admin console too.
2. Add this to the tailnet's policy. With `autoApprovers`, you don't have to approve each private address by hand:

   ```json
   "tagOwners": {
     "tag:drydock-server": ["autogroup:admin"],
     "tag:drydock-app": ["autogroup:admin", "tag:drydock-server"]
   },
   "autoApprovers": {
     "services": {"tag:drydock-app": ["tag:drydock-server"]}
   }
   ```

   Also let your Mac reach `tag:drydock-server` on port 22 and `tag:drydock-app` on port 443, if your policy limits that.
3. Make an OAuth client with the scopes Devices Core, Auth Keys and Services, each read and write. Where it asks for a tag, choose `tag:drydock-server`. Keep its id and secret.

## Cloudflare

Only for public apps. Your domains have to be in one Cloudflare account.

Make an API token for those domains with these permissions:

- Account · Cloudflare Tunnel · Edit
- Zone · Zone · Read
- Zone · DNS · Edit

Give it to drydock at the first start, or later: in the Cloud tab, press Enter with the mark on `CLOUDFLARE`. To replace it, delete the item `cloudflare` in 1Password first.
