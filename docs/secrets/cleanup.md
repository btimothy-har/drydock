# When an app or a server goes

| You run | The token drydock keeps | The Environment and the service account |
|---|---|---|
| `app remove` | stays | stay |
| `app remove --purge` | deleted | stay |
| `server destroy` | stays | stay |

drydock never deletes an Environment or a service account. The plan of a purge and of a destroy says what stays, and so does the end of a destroy's run.

**A server made again** gets the secrets back without a new token. Make it with [`server new`](../servers/make.md), add the app under the same name, then press `r` on its page or run `drydock app secrets <server> <app>`.

**If it doesn't come back,** or you no longer need an app's secrets, clean up:

1. On 1password.com, choose **Developer**, then **Service accounts**, and open the account. Under Token, choose **Revoke Token**: from then on it can read nothing. Delete the account too, if the page offers it. Leave an account that another app still uses.
2. In the 1Password app, open **Developer** > **View Environments**, choose the Environment, then **Manage Environment** > **Delete environment**. This can't be undone.
3. After a `server destroy`, delete the items `service account <server> <app>` in drydock's vault, and the item in which you saved the token yourself.
