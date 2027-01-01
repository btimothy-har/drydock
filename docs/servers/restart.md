# Restart a server

Restarts a server. On the screen, `R` on the server's page does the same.

```sh
drydock server restart <name>
```

Its apps go down for a moment and come back with their secrets. Each app has up to 5 minutes to end before it is killed, all of them at the same time: its units and containers say [how long they need](../apps.md#how-long-the-app-has-to-end). drydock waits until the server answers after its new start. It refuses while the server is updating itself.

A server gets the 5 minutes with its next [`server update`](update.md) from a current drydock; until then an app has 5 seconds. A drydock 0.8.0 that changes such a server leaves the limit of each app it finds. An app it adds has 5 seconds until the next update from a current drydock. Its `server destroy` waits only 45 seconds for the apps to end, and then destroys the machine all the same.

drydock restarts a server only when you ask for it here. Vultr may also restart one when `server update` changes the machine's settings there, and that plan says so first. The server's page says when one is due, also when Ubuntu's own daily security updates are what needs it.
