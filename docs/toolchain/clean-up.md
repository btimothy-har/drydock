# Clean-up

## Old versions

Each time drydock installs or changes a toolchain, it keeps the current version, and the one before it for 30 days from the switch. It removes the other versions older than 30 days, along with the files only they used, and the links of old versions whose files are already gone. It never touches another account's files. If the removal fails, the switch still counts as done, and drydock shows the warning, with the last lines of what went wrong, as notes of the run.

## Cleaning the Nix store

### On your Mac

On your Mac, `base` cleans the Nix store every Sunday at 04:30, or when the Mac next wakes if it was asleep then. A Mac that was shut down waits for the next Sunday.

It first applies the 30-day rule above to your own Nix profile as well as to Home Manager's versions: each switch adds a version to both, and each keeps nearly all the other's files. The current version always stays, and so does the one before it for 30 days from the switch. If you installed something with `nix profile` yourself, its old versions follow the same rule; what is installed now stays. The system's own profile is never touched.

Then it runs Nix's `nix-collect-garbage`, which deletes what nothing uses: what `nix build`, `nix run` and `nix develop` fetched or built, and the build recipes Nix writes each time it works out a toolchain. What a `result` link points to stays, and so does what a running build uses, what a program has open, and the tools of an open `nix develop`.

You can lose:

- the tools of a `nix develop` or `nix shell` you have left, what `nix run` fetched, and builds made with `--no-link`. Nix downloads or builds them again the next time you use them, so they aren't there if you are offline. To keep a dev shell's tools, open it with `nix develop --profile <a file name>`
- tools you aren't running at that moment in a shell that macOS itself supplies, such as `nix shell` or `nix develop -c zsh` with `/bin/zsh`: macOS hides what such a shell uses. Leave it and open it again

macOS lets only you change an app signed by a registered developer, such as Ghostty, so the job leaves an old one in the store. If an earlier clean-up stopped partway at such an app, the job stops there too, and its log says `Operation not permitted`. To clear old apps, run `sudo nix-collect-garbage` in your terminal once, and let the terminal change apps if macOS asks.

The last run's log is `~/.local/state/drydock/store/clean-up.log`. If a run fails, nothing else changes, and the next one tries again.

### On a server

A server cleans its store every Sunday at about 04:30, in its own time zone, or after its next start if it was off then. It removes versions older than 30 days by the same rule, from the toolchain of `admin`, from drydock's own account and from the container tools the apps share. Then it runs `nix-collect-garbage` for the whole server.

What running programs and containers use stays, and so does a store path that a running program was started with, or that is named in a unit file in an app's `~/.config/systemd/user`. A store path that an app names anywhere else, such as in a script, isn't kept: use the programs on its `PATH`, or give it a root with `nix build --out-link`.

While it runs, a drydock command that changes the server stops and says another run holds it: run the command again a few minutes later.

`drydock server new` sets the clean-up up on a new server, and `drydock toolchain <server>` on an older one. If that step fails, the toolchain is still switched, and drydock shows a warning. To see the last run, or to run it now:

```sh
ssh admin@<server> journalctl -u drydock-store-clean-up
ssh admin@<server> sudo systemctl start drydock-store-clean-up
```
