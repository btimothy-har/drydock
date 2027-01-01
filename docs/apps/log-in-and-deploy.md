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

The job also has to join your tailnet:

1. In the tailnet's policy, add a tag `tag:ci` to `tagOwners`, and let it reach `tag:drydock-server` on port 22.
2. Make another OAuth client, with the scope Auth Keys, read and write, and that tag.
3. Give GitHub its id and secret, with `gh secret set TS_OAUTH_CLIENT_ID` and `gh secret set TS_OAUTH_SECRET`.

These are the steps of the job:

```yaml
- uses: actions/checkout@v7
- uses: tailscale/github-action@v4
  with:
    oauth-client-id: ${{ secrets.TS_OAUTH_CLIENT_ID }}
    oauth-secret: ${{ secrets.TS_OAUTH_SECRET }}
    tags: tag:ci
- env:
    DEPLOY_KEY: ${{ secrets.DEPLOY_KEY }}
    DEPLOY_HOST_KEY: ${{ vars.DEPLOY_HOST_KEY }}
  run: |
    mkdir -p ~/.ssh
    echo "test1 $DEPLOY_HOST_KEY" >> ~/.ssh/known_hosts
    eval "$(ssh-agent)"
    printf '%s\n' "$DEPLOY_KEY" | ssh-add -
    scp compose.yaml app-web@test1:web/
    ssh app-web@test1 'cd web && podman-compose pull && systemctl --user restart web'
```

Keep the `printf`, or ssh refuses the key. Without the `podman-compose pull`, the app runs on with the images it has.

Removing the app with `--purge`, or destroying the server, deletes the key. Afterwards, run the two `op read` lines again, as the new app or server has keys of its own.
