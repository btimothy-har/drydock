# Install and update

## Install

On a Mac with Apple silicon:

```sh
curl -fsSL https://raw.githubusercontent.com/btimothy-har/drydock/main/install.sh | sh
```

This puts `drydock` in `~/.local/bin`. If that folder isn't on your `PATH`, the script says so.

You also need the [1Password app and its command line](accounts.md#1password), and OpenTofu.

## OpenTofu

Install [OpenTofu](https://opentofu.org/docs/intro/install/) 1.8 or newer, so that `tofu` is on your `PATH`.

## Update

```sh
drydock update
```

This puts the newest release in place of the drydock on your Mac. Your servers stay as they are until you [update them](../servers/update.md). If you use several Macs, update drydock on all of them.

## Completion with Tab

To complete drydock's commands and flags with Tab, add a line to your shell's file. A Mac with a [toolchain](../toolchain.md) has it already.

```sh
eval "$(drydock completion zsh)"    # in ~/.zshrc
eval "$(drydock completion bash)"   # in ~/.bashrc
```

## From source

On any Mac, with Rust 1.89 or newer:

```sh
git clone https://github.com/btimothy-har/drydock
cd drydock
cargo build --release --manifest-path crates/drydock/Cargo.toml
```

Put `crates/drydock/target/release/drydock` on your `PATH`. To update it, run `git pull` and build again.

A server made with such a drydock builds its own program, which takes several minutes, 700 MB of free memory and 4 GB of free disk.
