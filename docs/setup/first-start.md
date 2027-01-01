# First start

1. Run `drydock`, in a terminal of at least 80 by 24 characters.
2. Fill in the form:
   - Vultr API key
   - Vultr private network: its description
   - Tailscale client id and client secret
   - Cloudflare API token, if you want public apps
3. Press Ctrl-s. drydock checks the values and keeps them in your vault. If one is wrong, it says which, and you correct it.

You then see the Cloud tab, with your servers, apps and volumes. The bottom line always shows the keys you can press. Every change shows its plan first, and nothing happens before your yes.

## The SSH agent file

drydock offers to add its vault to 1Password's SSH agent. Press `y`. With it, your own `ssh` can log in to your servers and apps, and 1Password asks for your approval. Without it, only drydock can.

## Region and size

New servers are made in Singapore (`sgp`) with the size `vc2-1c-2gb`, unless you say otherwise. To change that, edit the item `settings` in your vault. New volumes are always made in that region.
