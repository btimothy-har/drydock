# First start

1. Run `drydock`, in a terminal of at least 80 by 24 characters.
2. Fill in the form with the keys of your [accounts](accounts.md). Tab goes to the next field.

   ![The form "first start": Vultr API key, Default region sgp, Vultr private network, Tailscale client id, Tailscale client secret, and Cloudflare API token, which is optional. Keys show as dots](../pictures/first-start.svg)

   - **Default region** is where your servers and volumes are made. After the Vultr key, press Space to choose from Vultr's list.
   - **Vultr private network** is the name you gave it. It has to be in that region.
   - The **Cloudflare** token is for public apps, and you can add it later.
3. Press Ctrl-s. drydock checks the values and keeps them in your vault. If one is wrong, it says which, and you correct it.

## The Cloud tab

You then see the Cloud tab, which is empty at first. Later it shows your servers with their apps, your volumes and your Cloudflare domains:

![The Cloud tab: the server test1, which is marked, with its app web under it, the volume test1-data, and the Cloudflare domains example.com and example.org](../pictures/cloud.svg)

- Up and Down move the mark `>`. **The keys in the bottom line are for the marked row:** `n` makes a server when the mark is on a server, and a volume when it's on a volume.
- Enter opens the page of a server or an app, and Esc goes back.
- Every change shows its plan first, and nothing happens before your yes. If the plan is longer than your terminal, scroll to its end with Down first.
- Tab goes to the Local tab, for the [tools on your Mac](../toolchain/mac.md).

## The SSH agent file

To log in to your servers and apps with `ssh`, turn on [1Password's SSH agent](https://www.1password.dev/ssh/get-started) and set up `ssh` to use it, as the 1Password app shows. After the first start, and each time you open drydock until it's done, drydock offers to add its vault to the agent's file: press `y`.

## Region and size

New servers start with your default region and the size `vc2-1c-2gb`, and new volumes are made in that region. To change either, edit the item `settings` in your vault. Your servers share one [private network](accounts.md#vultr), so keep the region to the one that network is in.
