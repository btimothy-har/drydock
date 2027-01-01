# Commands

Every command but [`update`](#update) shows its plan, then asks before it changes anything. Answer `y`, or pass `--yes`. A destroy asks you to type a name instead.

| Flag | What it does |
|---|---|
| `--dry-run` | shows the plan and stops |
| `--yes` | answers the question for you. With no terminal and no `--yes`, nothing happens |
| `--json` | prints the plan, then one JSON line per event. It never asks, so add `--yes` to change anything |

You need to have done the [first start](setup.md#first-start). Until then these commands stop with "the first start has not been done". `drydock --version`, `drydock update`, `drydock storage list` and `drydock toolchain --local` work without it.

If a run stops or fails, run the same command again. It carries on where it left off. A plain command ends with `finished: done`, `failed` or `stopped`. If drydock can't reach a server, it says `No response from <server>. Check it is online, then run again`.

## update

Replaces drydock on your Mac with the newest release.

```sh
drydock update
```

It says which version you have and which is the newest, and changes something only when the newest is newer. It downloads the program, checks it against the release's `SHA256SUMS`, and puts it where the drydock you ran is (through a link, the file the link points to). Until that last move your old program is left as it is, so a lost connection or a stop harms nothing: run it again.

It needs no 1Password, no server and no setup. If it can't write to the folder drydock is in, it says so. A drydock built from a clone isn't replaced: update the clone with `git pull` and build it again.

It updates your Mac only. Your servers get what is new with [`drydock server update <name>`](#server-update).

## server new

Makes a server.

```sh
drydock server new <name> [--region <region>] [--size <size>] [--storage <GB|volume> [--standard]] [--profile <profile>]... [--package <name>]...
drydock server new test1 --region sgp --size vc2-1c-2gb
```

It creates the machine at Vultr, on your private network only, waits for it to join your tailnet, installs drydock's server program on it, gives its `admin` account a [toolchain](toolchain.md) and records the server in 1Password. Region and size default to the ones in your `settings` item. When it's done, log in with `ssh admin@test1`.

If a run stops, fails or is cut off before it's done, run the same command again, with the same flags. It won't make a second machine: it finishes the server. Once a server is made, `server new` refuses its name and changes nothing: bring it up to date with `drydock server update <name>`, change its toolchain with `drydock toolchain <name>`, or run `drydock server destroy <name>` to start over. A name you destroyed makes a new server, with nothing of the old one.

The install depends on how you got drydock. An installed release has the server download a program, checked against a hash built into drydock. A build from a clone has the server build the program, which takes several minutes on a small server. See [setup](setup.md#the-server-program).

Every new server's toolchain has the profiles `base` and `private`. `--profile` and `--package` add more:

```sh
drydock server new test1 --profile development
```

`--storage` gives the server a volume:

```sh
drydock server new test1 --storage 50            # a new 50 GB volume, called test1-data
drydock server new test1 --storage 50 --standard # the same, of the standard kind
drydock server new test1 --storage data          # the free volume called data
```

A new volume is made in your default region (the one in your `settings` item), so the server has to be in that region too. drydock attaches the volume once the server is installed, and the server mounts it at `/data`. It stops without changing anything if no volume has that name, if the volume is in another region than the server, or if you ask for a size and kind that don't match a volume that already exists. A server holds one volume. More in [storage](#storage).

## server update

Brings a whole server up to date, in one plan with one yes. On the screen, `u` on a server does the same.

```sh
drydock server update <name> [--dry-run] [--yes] [--json]
```

| Part | What happens |
|---|---|
| drydock's own program and setup on the server | the current `drydock-server` is installed, and what differs in drydock's setup is put right |
| the login key of an app that drydock 0.7.0 or older added | replaced with one your own ssh is offered, once: see [an app from an older drydock](#an-app-from-an-older-drydock) |
| Ubuntu's packages | every package with a newer version is updated. No package is removed, no settings file you or drydock changed is replaced, and no question is asked. Ubuntu's release stays the same |
| Tailscale | moves to the version drydock pins, which is at least 5 days old. A newer one on the server is left as it is |
| the toolchain | switched as [`drydock toolchain <name>`](toolchain.md) does, with the profiles and packages it has |
| the recipe | what differs in the machine's settings at Vultr, or in its join key, is changed in place |

The plan names each package with its version now and its next one, and shows a part of the server or the recipe only when something in it differs. When nothing is to be changed, it says `nothing to change` and asks nothing.

**While it runs.** The server updates its packages and Tailscale by itself, so it doesn't matter if your connection drops, and it will drop for a moment when Tailscale changes. The server keeps the new Tailscale only once drydock has logged in again, which it does by itself. If nobody logs in within 10 minutes, the server puts the old version back. If drydock was cut off, run the same command again: it follows the update that is under way.

**A part that fails** doesn't keep the others from running. The run then ends as `failed` and says why.

**What it leaves to you** is a row marked `by hand`, which the run repeats at its end:

- a recipe that would replace the machine. To have it, run `drydock server destroy`, then `drydock server new`
- a package that keeps Ubuntu's packages from being updated. The row names it and says what to do. If what it depends on can't be installed, Ubuntu's own daily security updates install nothing either
- a toolchain that can't be planned, for example because the server's lists can't be read. The row says why
- the server itself, when it doesn't answer and something differs at Vultr: only that is changed. When nothing differs there, the command stops
- an app's address that differs. If a change of the app's addresses was cut off, run that change again: an add would turn on again what it turned off. Else run the app's add or remove again

A server never restarts for Ubuntu's packages or Tailscale. If one is needed, the run says so at its end: see [server restart](#server-restart). When a machine setting at Vultr changes, Vultr may restart the machine, and the plan says so.

It stops without changing anything if 1Password holds no server of that name (`server new` makes it) or one that isn't finished (run the same `server new` again).

## server restart

Restarts a server. On the screen, `R` on the server's page does the same.

```sh
drydock server restart <name> [--dry-run] [--yes] [--json]
```

Its apps go down for a moment and come back with their secrets. Each app has up to 5 minutes to end before it is killed, all of them at the same time: its units and containers say [how long they need](secrets.md#how-long-the-app-has-to-end). drydock waits until the server answers after its new start. It refuses while the server is updating itself.

A server gets the 5 minutes with its next [`server update`](#server-update) from a current drydock; until then an app has 5 seconds. A drydock 0.8.0 that changes such a server leaves the limit of each app it finds. An app it adds has 5 seconds until the next update from a current drydock. Its `server destroy` waits only 45 seconds for the apps to end, and then destroys the machine all the same.

drydock restarts a server only when you ask for it here. Vultr may also restart one when `server update` changes the machine's settings there, and that plan says so first. The server's page says when one is due, also when Ubuntu's own daily security updates are what needs it.

## server destroy

Removes a server.

```sh
drydock server destroy <name> [--purge]
```

It takes down the server's apps (their Services and Cloudflare entries), removes the machine from Vultr and Tailscale, and deletes the apps' login keys and the server's item in 1Password. You type the server's name to confirm.

If its apps have [secrets](secrets.md), their Environments, their service accounts and the tokens drydock keeps all stay, so that a server made again can have the secrets back. The plan and the end of the run say so. If the server doesn't come back, [clean them up](secrets.md#when-an-app-or-a-server-goes) yourself.

A volume on the server is unmounted first and then kept. For that the apps are stopped, each with up to 5 minutes [to end](secrets.md#how-long-the-app-has-to-end). It stays in your account, free, and `drydock storage attach` can put it on another server. With `--purge` the volume is deleted too, and drydock asks you to type the volume's name as well. `--yes` doesn't answer that question, so it needs a terminal.

It stops without changing anything if the server has a public app and Cloudflare isn't set up, doesn't answer or refuses the token. If drydock can't tell which Tailscale machine is the server's, it leaves it and tells you to remove it in Tailscale's console.

## app add

Adds an app to a server.

```sh
drydock app add <server> <app> [--port <port>] [--private] [--public <domain>]
drydock app add test1 web --private
drydock app add test1 blog --public example.com
```

What the app has to do to run there is in [apps](apps.md).

Give `--private`, `--public` or both. `--private` makes the address `<app>.<your tailnet>`, served over https and reachable only on your tailnet. `--public example.com` makes `<app>.example.com` through a Cloudflare Tunnel. The domain must be one your Cloudflare token can see. Without `--port`, drydock picks a free port on the server, from 10000 to 19999.

It makes the app's login key (an item in 1Password), makes the addresses, runs the app on the server, and waits up to five minutes for a private name to answer. You then log in to it with `ssh app-<app>@<server>`: see [logging in to an app](#logging-in-to-an-app).

If your tailnet's policy doesn't approve the host automatically, approve it in Tailscale. The plan says so, and the wait fails until you do. Then run the same command again. If the name still doesn't answer after five minutes, drydock tells you the likely cause: the host isn't approved, or your policy has no grant from your Mac to the apps' tag.

It stops without changing anything if:

- another server's app has the name
- a Service or DNS record with that name already exists in your accounts and drydock didn't make it
- OpenTofu's plan would change more than the addresses: `drydock server update <server>` shows that change and, when it is in place, makes it
- you gave `--public` and Cloudflare isn't set up, doesn't answer or refuses the token, or the host isn't `<app>.<one of your token's domains>`

An app that is on the server already keeps the addresses it has: to change them, see [app address](#app-address). Its port changes only when you remove it first.

## app address

Changes the addresses of an app that stays on its server: private, public, both, or another domain.

On the screen, press Enter on the app's row of the Cloud tab, then `a`. Private and Public are set as the app has them. Space turns one on or off, and the arrows pick the domain. Enter shows the plan, and `y` runs it.

The command does the same. Give it every address the app is to have, for one you leave out is turned off:

```sh
drydock app address <server> <app> [--private] [--public <domain>] [--dry-run] [--yes] [--json]
drydock app address test1 web --private
drydock app address test1 web --private --public example.com
```

- **With Public on, anyone on the Internet can reach the app at that address.** drydock puts no login in front of it. The plan says who can reach the app after the change, and which address stops working.
- The app keeps running. Its port, home, data, login key and [secrets](secrets.md) stay as they are, and so do the addresses of the other apps.
- At least one address stays on. To take the app off the server, use [`drydock app remove`](#app-remove).
- For another domain, the old address goes down before the new one is made, so neither answers for a moment.

If the change is cut off or fails, run it again, or press `r` on the screen: it finishes what is left. Until then drydock still shows an address that was to go, even if it is down already. An add or a change of another app doesn't bring a public address back that is down: its plan names that address and says what to run.

It stops without changing anything for the same reasons as [`app add`](#app-add), and while the server's data [moves to another volume](#moving-a-servers-data-to-another-volume).

## Logging in to an app

```sh
ssh app-web@test1
```

This opens a terminal as the app `web` on the server `test1`. Each app has a login key of its own, which 1Password makes and keeps as the SSH Key item `login key <server> <app>`. Your ssh is offered it by 1Password's [SSH agent](setup.md#the-ssh-agent-file).

- The key opens that app's account and no other. It can't forward ports or your ssh-agent.
- No other key opens the account, not even the admin key. A key the app puts in its own `~/.ssh/authorized_keys` is ignored.
- The agent offers the keys of your vault one after another. drydock's servers accept 100 tries per login, so up to 99 other keys may come first. sshd's own limit is 6.

### Deploying from GitHub Actions

Give the job the app's own login key, never the admin key, which opens the whole server. These two commands hand GitHub the app's key and the server's host key without showing them. Run them in the repository that deploys the app:

```sh
op read "op://drydock/login key test1 web/private key?ssh-format=openssh" | gh secret set DEPLOY_KEY
op read "op://drydock/server test1/machine/host key" | gh variable set DEPLOY_HOST_KEY
```

If your vault isn't called `drydock`, put its name after `op://`.

The job also needs:

- your tailnet, for example through [Tailscale's GitHub Action](https://tailscale.com/kb/1276/tailscale-github-action), and a tailnet policy that lets it reach port 22 of the server
- the server's host key in its `known_hosts`, as the line `test1 <the host key>`
- a newline at the end of the key. `gh` drops it, and ssh refuses the key without it. This puts it back and gives the key to an ssh-agent, with no file: `printf '%s\n' "$DEPLOY_KEY" | ssh-add -`

### An app from an older drydock

drydock 0.7.0 and older kept an app's key in a Secure Note, which 1Password's agent doesn't offer. 1Password's command line can't turn it into an SSH Key item, so the next `drydock server update <server>` (`u` on the screen) gives each such app a new key, once. The plan has a row for the new key and one for the old key's removal.

- **Whatever uses the old key elsewhere, such as GitHub, stops working** and needs the new one.
- The old note is deleted only once the server has the new key. If the update stops on the way, one of the two keys still opens the app: run it again.

Use the same, current drydock on every Mac. A Mac with 0.7.0 still works with such a server and vault, with these limits:

- When it changes an app or the server, the app's key gives no terminal any more, only commands and file copies. The next `drydock server update` from a current drydock brings the terminal back.
- An app it adds has its key in a note again, until that same update.
- While an update that was cut off has left both the note and the new item, it can't tell them apart and deletes neither. A purge still removes the app, its account and its home from the server, and a `server destroy` still destroys the server; each then fails at the login key. Run the same command again from a current drydock: it deletes both items.

## app remove

Takes an app down.

```sh
drydock app remove <server> <app> [--purge]
```

It removes the app's Service, Cloudflare route and DNS record, and the tunnel if this was the last public app, then takes the app off the server, which waits up to 5 minutes for the app [to end](secrets.md#how-long-the-app-has-to-end). The app's account, home and login key stay, and so does the token for its [secrets](secrets.md), so adding the app again brings it back. For its secrets, then run [`drydock app secrets`](#app-secrets).

`--purge` deletes the account, the home, the login key and the kept token too. It leaves the app's 1Password Environment and service account, and its plan says so: [how to delete them](secrets.md#when-an-app-or-a-server-goes). On a server with a volume, it also deletes `/data/<app>` and everything in it. A plain remove keeps `/data/<app>`. The delete only goes ahead if `/data` is mounted from that volume's disk. If it isn't, the purge fails, says so, and you fix that and run the purge again.

If the remove is cut off or fails, run it again, or press `r` on the screen: it finishes what is left. The app's public address goes down first of all. Once it is down, an add or a change of another app doesn't bring it back: its plan names that address and says what to run.

It stops without changing anything if OpenTofu's plan would also change the machine (`drydock server update <server>` shows that change), if the app is public and Cloudflare isn't set up, doesn't answer or refuses the token, or if the plan would make an address for an app that stays (if a change of that app's addresses was cut off, run that change again first, else its add or remove).

## app secrets

Has the server read an app's secrets again from its 1Password Environment, and shows their names.

```sh
drydock app secrets <server> <app> [--dry-run] [--yes] [--json]
```

Run it after you changed a secret in 1Password, and for an app you added again on a server made again. It never shows a value. A running app keeps the old values until you restart it.

It doesn't ask for an Environment or a token. If the app has no Environment or needs a token, it changes nothing and says to open the app's page: run `drydock` and press Enter on the app's row of the Cloud tab. The whole path is in [secrets](secrets.md).

## storage

Gives a server a disk for its apps' data that stays when the server is destroyed. The volume is mounted at `/data`, and each app gets a folder there, `/data/<app>`, owned by the app's account and closed to every other account. What a volume is, and its kinds, are in [Vultr's block storage documentation](https://docs.vultr.com/products/storage/block-storage).

```sh
drydock storage new <name> <GB> [--standard]
drydock storage attach <name> <server>
drydock storage grow <name> <GB>
drydock storage move <old> <new>
drydock storage destroy <name>
drydock storage list
```

`new`, `attach`, `grow`, `move` and `destroy` take `--dry-run`, `--yes` and `--json`. To give a server a volume as you make it, use [`server new --storage`](#server-new).

- **`new`** makes the volume at Vultr. It's `performance` unless you pass `--standard`. `drydock storage new data 50` makes a 50 GB volume called `data`. A name is lowercase letters, digits and dashes, starting with a letter, up to 32 characters.
- **`attach`** puts the volume on a server and mounts it at `/data`. If the disk is empty, drydock formats it first. If it holds data, drydock mounts it as it is, and never formats over data.
- **`grow`** makes the volume bigger. If it's attached, the server's filesystem grows in the same run.
- **`move`** moves everything on a server's volume to another one, which takes its place. See [moving a server's data](#moving-a-servers-data-to-another-volume).
- **`destroy`** deletes the volume and its data. It asks you to type the volume's name, and `--yes` doesn't answer that. It stops if the volume is still on a server.
- **`list`** shows each volume and the server it's on, read from 1Password only. It takes no flags:

  ```
  data      50 GB  performance  test1
  spare    100 GB  standard     free
  ```

Limits:

- A volume is on one server at a time, and a server holds one volume. Destroying the server frees its volume, and so does a [move](#moving-a-servers-data-to-another-volume) of its data to another one.
- A volume and its server must be in the same region. A new volume is made in your default region.
- A volume only grows, by at least 5 GB at a time, and its kind can't change. For a smaller one or another kind, make a new volume and move the data to it.

### What is kept and what is deleted

| You run | The volume | `/data/<app>` |
|---|---|---|
| `app remove` | stays | stays |
| `app remove --purge` | stays | deleted |
| `server destroy` | stays, free | stays on the volume |
| `server destroy --purge` | deleted | deleted with it |
| `storage move` | the old one stays, free | moves to the new volume; a copy stays on the old one |
| `storage destroy` | deleted | deleted with it |

A destroyed server's volume stays in your account, free. Put it on another server with `storage attach`, or `server new --storage <name>`.

`server destroy --purge` and `storage destroy` ask you to type the volume's name. `--yes` doesn't answer that, so they need a terminal.

`app remove --purge` deletes `/data/<app>` only if `/data` is mounted from that volume's disk. If it isn't, the purge fails and says so. Fix that and run the purge again.

### Moving a server's data to another volume

```sh
drydock storage new bigger 100
drydock storage move data bigger
```

On the screen, `m` on the volume of a server does the same, and offers the free volumes of its region.

The new volume has to be new, empty, in the server's region and large enough. **One that was used before is refused**, so a move back to the old volume isn't possible: make another new one.

What happens, in one plan with one yes:

1. The server gets the current drydock's setup, and says whether the new volume has room.
2. The new volume is attached beside the old one.
3. The server copies `/data` while the apps run. The run shows how far it is.
4. **The apps are stopped.** The server copies what changed since, compares both volumes by content, puts the new one at `/data` and starts the apps.
5. The old volume is taken off the server, while it runs, and recorded as free.

The server does steps 3 and 4 by itself, so it doesn't matter if your connection drops or your Mac sleeps. If a run is cut off anywhere, run the same command again: it finishes the move. Until then, commands that change the server or its volume either work on the right volume or stop and name the command that finishes the move.

**How long the apps are down.** From the stop to the end of step 4. For the comparison, all the data on both volumes is read, because a file can change without a new time or size. So the more data, the longer, however little had changed.

**How the apps end and which come back.** drydock stops each app's systemd user manager and starts it again, and starts or stops no container itself. Each app has up to 5 minutes [to end](secrets.md#how-long-the-app-has-to-end). What starts with the server runs again. A container that no unit starts, for example one from `podman-compose up -d`, gets its own stop signal and stop time too, but stays stopped. The end of the run names each one, also when the move gave up after it had stopped the apps.

While the apps are stopped, a login to an app works, but `systemctl --user` doesn't, and `/data` can't be written to. A deploy that runs then fails. Run it again after the move.

**The old volume** keeps its data as it was at the switch. It goes on costing money until you delete it with `drydock storage destroy <old>`, which only you do.

**When a move gives up,** the apps run on the old volume as before, and the run says why. Mostly you put that right and run the same command again. If the new volume itself is refused, because it isn't empty or is too small, it stays attached and no move can use it. To get rid of it:

1. Take it off the server in Vultr's console. We haven't seen whether that restarts the server.
2. Run `drydock storage destroy <new>`.
3. Make another one with `drydock storage new`.

**A Mac with drydock 0.8.0** doesn't know about moves. It does no harm, but use the current one on every Mac:

- During a move, its changes to the server work on the old volume until the apps are stopped, or are refused. From then until the move has ended, the server refuses them. Its `server destroy` stops while two volumes are on the server.
- After the move, it works with the new volume. Only if `/data` isn't mounted does it refuse to mount it, with `/data on the root disk is not empty`. `drydock server update <server>` from a current drydock mounts it.
- A volume that 0.8.0 freed isn't recorded as used before. A move to it is refused only once it is attached.

## toolchain

Gives a server's `admin` account, or your own account on your Mac, its tools.

```sh
drydock toolchain <server> [--profile <profile>]... [--package <name>]...
drydock toolchain --local [--profile <profile>]... [--package <name>]...
```

Each profile and package takes its own flag. The lists you give replace the ones kept on the server, or on your Mac with `--local`, and the ones you leave out stay. What the profiles hold, where the lists are kept, and what each run changes, is in [toolchain](toolchain.md).
