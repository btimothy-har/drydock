# Toolchain

A toolchain is the set of tools and settings drydock gives the account you work in: the `admin` account on a server, and your own account on your Mac. It is made of profiles, which you pick per machine. drydock builds it with Nix and Home Manager.

## The packages' versions

Every package comes from one pinned revision of nixpkgs and of Home Manager, in `toolchain/flake.lock` in drydock's repository, except the coding agents of the `agents` profile, which come from a second pinned nixpkgs that follows a faster channel, so they know new models sooner. Each day, the repository moves the pin to the newest revisions at least 3 days old, and the agents' nixpkgs to the newest at least 1 day old. Each time drydock plans a toolchain, it reads the pin from the repository's `main` branch, so a machine gets the newest pin without a new drydock.

The toolchain row of a plan names the pin by the day of its nixpkgs, such as `toolchain: base, private · versions from 17 Dec`. When a change moves the machine to another day, the row ends with `was <day>`, the day of the versions the machine had until this run.

drydock takes the pin on `main` only if it pins the same sources as the pin drydock carries, each at a full revision with its hash, and none less than 3 days old (1 day for the agents' nixpkgs). If `main` can't be reached or its pin is refused, drydock keeps the newer of the pin the machine last switched to and the one it carries, and the row says why, such as `main could not be reached: kept the newest known`.

A newer pin can need a newer drydock. If a toolchain switch fails after the pin has moved, upgrade drydock and run the same command again.

## Pages

- [Profiles](toolchain/profiles.md)
- [Your Mac](toolchain/mac.md)
- [A server](toolchain/server.md)
- [Clean-up](toolchain/clean-up.md)

## Cleaning the Nix store

Each machine cleans its Nix store every week: see [cleaning the Nix store](toolchain/clean-up.md#cleaning-the-nix-store).
