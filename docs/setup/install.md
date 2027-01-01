# Install and update

## Requirements

- OpenTofu 1.8 or newer
- the 1Password app and its command-line client
- ssh (with ssh-agent and ssh-add) and curl
- Rust 1.89 or newer, only to build from source
- Nix, only to give your Mac a toolchain

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/btimothy-har/drydock/main/install.sh | sh
```

On a Mac with Apple silicon, this checks the download and installs `drydock` to `~/.local/bin/drydock`.

## From source

```sh
git clone https://github.com/btimothy-har/drydock
cd drydock
cargo build --release --manifest-path crates/drydock/Cargo.toml
```

Any Mac can build it: put `crates/drydock/target/release/drydock` on your `PATH`, and servers then [build their own program](../servers/make.md#the-server-program).

## Update

`drydock update` replaces drydock on your Mac with the newest release.

```sh
drydock update
```

It says which version you have and which is the newest, and changes something only when the newest is newer. It downloads the program, checks it against the release's `SHA256SUMS`, and puts it where the drydock you ran is (through a link, the file the link points to). Until that last move your old program is left as it is, so a lost connection or a stop harms nothing: run it again.

It needs no 1Password, no server and no setup. If it can't write to the folder drydock is in, it says so. A drydock built from a clone isn't replaced: update the clone with `git pull` and build it again.

It updates your Mac only. Your servers get what is new with [`drydock server update <name>`](../servers/update.md).

## OpenTofu

`tofu` must be on your `PATH`, or `DRYDOCK_TOFU` must say where it is. The first start and every plan check this first, and stop with:

> OpenTofu is not installed: drydock needs the program "tofu" on its PATH (https://opentofu.org/docs/intro/install/); or set DRYDOCK_TOFU to where it is
