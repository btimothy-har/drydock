# The daily limits

1Password limits how many requests all service accounts of your 1Password account make in 24 hours, together:

| Your 1Password account | Requests in 24 hours |
|---|---|
| 1Password, 1Password Families | 1,000 |
| 1Password Teams | 5,000 |
| 1Password Business | 50,000 |

There are hourly limits per token as well. The current numbers are on [1Password's page](https://www.1password.dev/service-accounts/rate-limits).

drydock's server program holds back so that it doesn't use them up:

- It tries at most 12 times in 24 hours for each app. A new token starts the count again.
- It reads nothing while fewer than 100 requests are left, or while 1Password says that there were too many.

The secrets an app already has stay in its file meanwhile.
