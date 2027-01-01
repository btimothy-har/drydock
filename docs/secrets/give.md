# Give an app its secrets

You do this once per app. The app must be on the server already ([`drydock app add`](../apps/addresses.md#add-an-app)).

1. Run `drydock`, go to the Cloud tab and press Enter on the app's row. The app's page opens.
2. Press `s`, then choose the Environment: a new one, which drydock makes and names `drydock <server> <app>`, or one you have. The app gets everything that is in it.
3. In the 1Password app, open **Developer** > **View Environments**, choose the Environment and type the secrets in.
4. Make the service account, as [below](#make-the-service-account), and copy its token.
5. Back on the app's page, press `t`, paste the token and press Enter. drydock shows dots and a count of characters, never the token.
6. drydock shows its plan. Press `y`. The server gets the token and reads the secrets, and the page lists their names.

The token can only be given on this page. No command takes it. drydock keeps it in its vault, in the item `service account <server> <app>`.

If you stop halfway, open the page again. It shows what is still missing.

## Make the service account

1Password has no command that gives a service account an Environment, so you do this part on its website.

1. Press `o` on the app's page, or open [Create a Service Account](https://start.1password.com/developer-tools/infrastructure-secrets/serviceaccount/?source=dev-portal). By hand, it is **Developer** > **Directory**, **Other** under Infrastructure Secrets Management, then **Create a Service Account**.
2. **Set up your service account:** give it a name. drydock's page suggests `drydock <server> <app>`. It doesn't need to create vaults.
3. **Vault access:** choose none.
4. **Environment access:** under **Choose environments**, tick this app's Environment and no other.
5. **Save service account token:** save the token in 1Password, then copy it. The website shows it only once.

A service account can't be changed later. To let it read another Environment, you make a new one.

### One service account for several apps

You can tick several Environments under **Choose environments** and give the same token on the page of each of those apps. That saves work, and costs this:

- Whoever gets hold of the token can read the secrets of all those apps.
- If it leaks, you give a new token on the page of each of them.
- For a further app you need a new service account, since the old one can't be changed.

## How the app reads them

What else drydock expects of an app is in [apps](../apps.md).

The file holds one `NAME=value` line per secret:

```
API_KEY=example
DATABASE_URL=postgres://web:example@localhost/web
```

- Only the app's own account, `app-<app>`, can read it, besides root and drydock's own account on the server.
- Each value is exactly what is in 1Password. Type it there as it is, with no quotes around it and no backslashes added.
- A name may hold letters, digits and `_`, and can't start with a digit. The server leaves out a secret with another name, one whose name occurs twice and one whose value has several lines, and says which.
- Don't load the file with a shell's `source`: the shell would act on a `$`, a quote or a space in a value.

### A value in a systemd unit

systemd reads some values differently from how they are in the file:

| A value with | What the app gets | What to do |
|---|---|---|
| a backslash, such as `a\b` | the value without it, `ab` | choose another password |
| quotes around it, or one at its start | the value without the quotes | take them out in 1Password |
| a space or tab at its start or end | the value without it | choose another password |
| a quote at its start that is never closed, or a backslash at its end | the secrets after it become part of this value, and the app doesn't get them | change it before you use the file |

Everything else arrives as it is: JSON, `$`, `#`, `%` and quotes further in. Each time the server reads the secrets, it names the ones systemd would change. If you can't change such a value, run the app in a container: podman changes none of them.

## A Mac with an older drydock

A drydock from before this feature can't change the apps or the volume of a server whose apps have secrets. The server refuses it with a message about an unknown field, and none of the server's apps change. It also doesn't say what a purge or a destroy leaves behind, and a purge leaves the kept token. [Update it](../setup/install.md), then run the same command again.
