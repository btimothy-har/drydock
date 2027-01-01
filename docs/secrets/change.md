# Change a secret

1. In the 1Password app, open **Developer** > **View Environments**, and change, add or delete the secret in the app's Environment.
2. Have the server read it again: press `r` on the app's page, or run

   ```sh
   drydock app secrets test1 web
   ```

3. **Restart the app.** Until then it runs on with the old values:

   ```sh
   ssh app-web@test1 systemctl --user restart web
   ```

   `podman restart` isn't enough: a container keeps the values it was made with.

To take all secrets away, delete them all in the Environment and do the same. If the server then says that it doesn't understand the answer, keep one secret with a harmless value.
