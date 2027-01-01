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
3. Give GitHub its secret: `gh secret set TS_OAUTH_SECRET`.

These are the steps of the job, on `ubuntu-latest`:

```yaml
- uses: actions/checkout@v7
- name: Join the tailnet
  env:
    TS_OAUTH_SECRET: ${{ secrets.TS_OAUTH_SECRET }}
  run: |
    curl -fsSL https://tailscale.com/install.sh | sh
    printf '%s?ephemeral=true&preauthorized=true' "$TS_OAUTH_SECRET" > "$RUNNER_TEMP/key"
    sudo tailscale up --auth-key="file:$RUNNER_TEMP/key" --advertise-tags=tag:ci --timeout=120s
    timeout 60 sh -c 'until sudo tailscale ip -1 test1; do sleep 2; done'
- name: Deploy
  env:
    DEPLOY_KEY: ${{ secrets.DEPLOY_KEY }}
    DEPLOY_HOST_KEY: ${{ vars.DEPLOY_HOST_KEY }}
  run: |
    mkdir -p -m 700 ~/.ssh
    echo "test1 $DEPLOY_HOST_KEY" >> ~/.ssh/known_hosts
    printf 'Host test1\n  ProxyCommand sudo tailscale nc %%h %%p\n' >> ~/.ssh/config
    eval "$(ssh-agent)"
    printf '%s\n' "$DEPLOY_KEY" | ssh-add -
    scp compose.yaml app-web@test1:web/
    ssh app-web@test1 'cd web && podman-compose pull && systemctl --user restart web'
```

Without the `podman-compose pull`, the app runs on with the images it has.

Removing the app with `--purge`, or destroying the server, deletes the key. Afterwards, run the two `op read` lines again, as the new app or server has keys of its own.
