# Remove an app

Takes an app down.

```sh
drydock app remove <server> <app>
```

It removes the app's private and public addresses, those of its [services](addresses.md#services-of-an-app) too, and the Cloudflare tunnel if nothing else is public, then takes the app off the server, which waits up to 5 minutes for the app [to end](../apps.md#how-long-the-app-has-to-end). The app's account, home and login key stay, and so does the token for its [secrets](../secrets.md), so adding the app again brings it back. For its secrets, then run [`drydock app secrets`](../secrets/change.md).

`--purge` deletes the account, the home, the login key and the kept token too. It leaves the app's 1Password Environment and service account, and its plan says so: [how to delete them](../secrets/cleanup.md). On a server with a volume, it also deletes `/data/<app>` and everything in it. A plain remove keeps `/data/<app>`. The delete only goes ahead if `/data` is mounted from that volume's disk. If it isn't, the purge fails, says so, and you fix that and run the purge again.

If the remove is cut off or fails, run it again, or press `r` on the screen: it finishes what is left. All the app's public addresses go down first. Once they are down, an add or a change of another app doesn't bring them back: its plan names them and says what to run.

It stops without changing anything if OpenTofu's plan would also change the machine (`drydock server update <server>` shows that change), if the app is public and Cloudflare isn't set up, doesn't answer or refuses the token, or if the plan would make an address for an app that stays (if a change of that app's addresses was cut off, run that change again first, else its add or remove).
