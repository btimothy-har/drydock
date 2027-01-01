# Make a server

```sh
drydock server new test1 --storage 50
```

Or press `n` on a server in the Cloud tab, and fill in the form.

This makes a server called `test1` with a new volume of 50 GB, called `test1-data`. **Vultr bills you for both** until you delete them. When it's done, log in with `ssh admin@test1`.

**Without `--storage`, all data on the server goes when the server does.** You can also [attach a volume](../storage/volumes.md) later.

What else you can choose:

- `--storage data`: a free volume you have
- `--storage 50 --standard`: a cheaper, slower volume
- `--region sgp --size vc2-1c-2gb`: where, and how large
- `--profile development`: more [tools](../toolchain/profiles.md) for yourself

A new volume is made in your [default region](../setup/first-start.md#region-and-size), and the server has to be in the same one.

If it stops or fails, run the same command again, with the same flags. It finishes the server and makes no second one.

Next: [put an app on it](../apps.md).
