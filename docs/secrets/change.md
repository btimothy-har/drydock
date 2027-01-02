# Change a secret

1. In the 1Password app, open **Developer** > **View Environments**, and change, add or delete the secret in the app's Environment.
2. Have the server read it again: in the Cloud tab, press Enter with the mark on the app, then `r`, and `y` on the plan.
3. **Restart the app.** Until then it runs on with the old values:

   ```sh
   ssh app-web@test1 systemctl --user restart web
   ```

   `podman restart` isn't enough: a container keeps the values it was made with.

To take all secrets away, delete them all in the Environment and do the same. If the server then says that it doesn't understand the answer, keep one secret with a harmless value.

## With the command

This is step 2, for the app `web` on `test1`:

```sh
drydock app secrets test1 web
```
