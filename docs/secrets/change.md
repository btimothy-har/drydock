# Change a secret, or take one away

Change, add or delete the secret in the Environment in the 1Password app. Then have the server read it again, with `r` on the app's page or with:

```sh
drydock app secrets <server> <app>
```

It ends with the names of the secrets the app now has.

**A running app keeps the old values until you restart it.** drydock doesn't restart it for you. A container has to be made again: `podman restart` keeps the values it was made with.

To take all secrets away, delete them all in the Environment and read again. If the server then says that it doesn't understand the answer and leaves the file as it was, keep one secret with a harmless value in the Environment.

## Read them again

`drydock app secrets` has the server read an app's secrets again from its 1Password Environment, and shows their names.

Run it after you changed a secret in 1Password, and for an app you added again on a server made again. It never shows a value.

It doesn't ask for an Environment or a token. If the app has no Environment or needs a token, it changes nothing and says to open the app's page: run `drydock` and press Enter on the app's row of the Cloud tab. The whole path is in [secrets](../secrets.md).
