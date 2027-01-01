# A server

Every new server gets a toolchain with `base` and `private`. Give it more profiles when you make it:

```sh
drydock server new test1 --profile development --profile desk --package sqlite
```

Change them with `p` on the server's page of the screen, or with the command below. Without a list, it brings the server's toolchain to the newest pinned versions and leaves the rest of the server alone. To bring the whole server up to date, its toolchain too, use [`drydock server update`](../servers/update.md).

```sh
drydock toolchain test1 --profile development
```

- Give each profile and each package its own flag. A list you give replaces the one kept on the server; a list you leave out stays as it is. To remove every extra package, remove them from the server's lists file, or, on a server without one, write the file with only the lists you keep.
- `base` and `private` are always on a server, so you don't need to give them.
- The lists are kept on the server, in the `admin` account's `~/.config/drydock/toolchain.json`, a JSON object with the fields `profiles` (the profiles besides `base` and `private`) and `packages`, such as `{"profiles": ["development", "desk"]}`. drydock writes the file whole, readable by `admin` only, before it changes the toolchain: `server new` with the toolchain it gives, and `drydock toolchain` when its plan shows it would. You can edit it over `ssh admin@<server>`, then run `drydock toolchain <server>`. A field that isn't one of these, a file that isn't valid JSON, or one `admin` can't read, stops the plan and says which server, which file and where in it.
- `drydock toolchain <server>` reads the lists from the server for every plan. If the server doesn't answer, there is no plan: check it is online, then run again. A server without the file, such as one made by an older drydock, starts from the toolchain it last switched to, or from `base` and `private` if it has none. That never includes `identity`: if the server had it, give it again with the server's other profiles, such as `--profile development --profile identity`, so that drydock goes on setting git's name and email there.
- 1Password no longer holds a server's lists: drydock ignores the `profiles` and `packages` fields of an older server's item and removes them the next time it writes the item.
- The plan says what changes: `install` the first time, `change` with the old and new versions, or `check … (unchanged)`, when nothing on the server changes.
- Neither a newer drydock nor a newer pin touches a server's toolchain until you run `drydock toolchain` or `drydock server update` for it.

The toolchain goes on the `admin` account only. It uses sudo for one thing, to set up the weekly [clean-up of the Nix store](clean-up.md#cleaning-the-nix-store), and doesn't touch the apps, their accounts or drydock's server program. Building it takes memory and disk space on the server, so a small server takes longest with `development`.

If `server new` fails at the toolchain, run the same `server new` again, with the same flags, to finish it. A `server new` gives the server the lists of its own flags, which are kept nowhere before its toolchain step. Once the toolchain is switched, a run again leaves it as it is, whatever lists you give. Change them with `drydock toolchain`.
