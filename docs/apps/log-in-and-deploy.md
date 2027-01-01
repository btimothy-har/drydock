# Log in and deploy

```sh
ssh app-web@test1
```

This opens a terminal as the app `web` on the server `test1`. Each app has a login key of its own, which 1Password makes and keeps as the SSH Key item `login key <server> <app>`. Your ssh is offered it by 1Password's [SSH agent](../setup/first-start.md#the-ssh-agent-file).

- The key opens that app's account and no other. It can't forward ports or your ssh-agent.
- No other key opens the account, not even the admin key. A key the app puts in its own `~/.ssh/authorized_keys` is ignored.
- The agent offers the keys of your vault one after another. drydock's servers accept 100 tries per login, so up to 99 other keys may come first. sshd's own limit is 6.

## Deploying from GitHub Actions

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

## An app from an older drydock

drydock 0.7.0 and older kept an app's key in a Secure Note, which 1Password's agent doesn't offer. 1Password's command line can't turn it into an SSH Key item, so the next `drydock server update <server>` (`u` on the screen) gives each such app a new key, once. The plan has a row for the new key and one for the old key's removal.

- **Whatever uses the old key elsewhere, such as GitHub, stops working** and needs the new one.
- The old note is deleted only once the server has the new key. If the update stops on the way, one of the two keys still opens the app: run it again.

Use the same, current drydock on every Mac. A Mac with 0.7.0 still works with such a server and vault, with these limits:

- When it changes an app or the server, the app's key gives no terminal any more, only commands and file copies. The next `drydock server update` from a current drydock brings the terminal back.
- An app it adds has its key in a note again, until that same update.
- While an update that was cut off has left both the note and the new item, it can't tell them apart and deletes neither. A purge still removes the app, its account and its home from the server, and a `server destroy` still destroys the server; each then fails at the login key. Run the same command again from a current drydock: it deletes both items.
