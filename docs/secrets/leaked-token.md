# If a token leaks

1. Sign in on 1password.com, choose **Developer**, then **Service accounts**, and open the account.
2. Under Token, choose **Rotate Token** and let the existing token expire **now**. The new token can read the same Environments.
3. On the app's page in drydock, press `t` and paste the new token. Do this for every app that uses the account.
4. Whoever had the token may have read the secrets. Replace them where they come from, change them in the Environment, [read them again](change.md) and restart the app.
