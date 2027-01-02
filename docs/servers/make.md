# Make a server

1. Run `drydock`. In the Cloud tab, with the mark `>` on a server or on `No servers yet.`, press `n`.
2. Fill in the form. Tab goes to the next field, and Space opens a list to choose from.

   ![The form "new server", filled in: Name test1, Region sgp, Size vc2-1c-2gb, Storage a new volume of 50 GB, Profiles base](../pictures/new-server.svg)

   - **Region** and **Size** are where the server runs and how large it is. They start as your [defaults](../setup/first-start.md#region-and-size).
   - **Storage** is the [volume](../storage.md) for your apps' data. Choose a new one and type its size in GB, or take a free one that you have. **With `off`, all data on the server goes when the server does.** You can also [attach a volume](../storage/volumes.md) later.
   - **Profiles** are [tools](../toolchain/profiles.md) for yourself.

   **For another region**, [make a private network](../setup/accounts.md#vultr) there too, with the same name as your first. The form tells you when a region has none. A new volume is made where the server is.
3. Press Enter to see the plan, and `y` to do it. **Vultr bills you for the server and its volume** until you delete them.

When it's done, log in with `ssh admin@test1`. The new volume is called `test1-data`.

If it stops or fails, press `r`. If you closed drydock, fill in the same form again. drydock finishes the server and makes no second one.

Next: [put an app on it](../apps.md).

## With the command

```sh
drydock server new test1 --storage 50
```

- `--storage data` takes a free volume, and `--storage 50 --standard` makes a cheaper, slower one.
- `--region sgp --size vc2-1c-2gb` and `--profile development` are the form's other fields.
