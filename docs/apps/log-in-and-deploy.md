# Log in and deploy

```sh
ssh app-web@test1
```

This opens the account of the app `web` on the server `test1`. Put your program or compose file there, and [set it up to run](run.md). To copy files:

```sh
ssh app-web@test1 mkdir -p web
scp compose.yaml app-web@test1:web/
```

The app's login key is in 1Password, and opens this one account only. If ssh is refused, check that your vault is in 1Password's [SSH agent file](../setup/first-start.md#the-ssh-agent-file).

## Deploying from GitHub Actions

Give GitHub the app's own key, **never the admin key, which opens the whole server**. Run these in the repository that deploys the app. They show nothing of the key:

```sh
op read "op://drydock/login key test1 web/private key?ssh-format=openssh" | gh secret set DEPLOY_KEY
op read "op://drydock/server test1/machine/host key" | gh variable set DEPLOY_HOST_KEY
```

If your vault isn't called `drydock`, put its name after `op://`.

The job first has to join your tailnet, for example with [Tailscale's GitHub Action](https://tailscale.com/kb/1276/tailscale-github-action). Your tailnet's policy has to let it reach the server on port 22. Then this step deploys:

```yaml
- env:
    DEPLOY_KEY: ${{ secrets.DEPLOY_KEY }}
    DEPLOY_HOST_KEY: ${{ vars.DEPLOY_HOST_KEY }}
  run: |
    mkdir -p ~/.ssh
    echo "test1 $DEPLOY_HOST_KEY" >> ~/.ssh/known_hosts
    eval "$(ssh-agent)"
    printf '%s\n' "$DEPLOY_KEY" | ssh-add -
    scp compose.yaml app-web@test1:web/
    ssh app-web@test1 systemctl --user restart web
```

Keep the `printf`: ssh refuses the key without the newline it adds.

Removing the app with `--purge`, or destroying the server, deletes the key. An app you add after that has a new one, and GitHub needs it.
