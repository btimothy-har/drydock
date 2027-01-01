# development

`development` is for a machine you build software on: Go, Rust and Ruby, build and test tools, and everything of [`runtime`](runtime.md). Take it for your Mac or a server you develop on; building it takes a small server a long time and much disk.

Every machine gets the tools of [`base`](base.md) as well. With `runtime` too, each tool is there once.

## Tools

The first column is the package's name in nixpkgs.

| Package | Start it with | What it does |
|---|---|---|
| `go` | `go` | the Go language |
| `rustc` | `rustc` | the Rust compiler |
| `cargo` | `cargo` | builds and tests Rust projects |
| `clippy` | `cargo clippy` | Rust's lints |
| `rustfmt` | `cargo fmt` | formats Rust code |
| `rust-analyzer` | your editor starts it | Rust's language server |
| `ruby` | `ruby`, `gem` | the Ruby language |
| `gnupg` | `gpg` | encrypts and signs |
| `tlaplus` | `tlc`, `pcal`, `tlasany`, `tlatex` | checks TLA+ specifications |
| `universal-ctags` | `ctags` | indexes the names in source code |
| `overmind` | `overmind` | runs the processes of a `Procfile` |
| `nodejs` | `node`, `npx` | Node.js, the newest line |
| `pnpm` | `pnpm` | Node.js's package manager |
| `npm` | `npm` | is pnpm under npm's name |
| `bun` | `bun` | a JavaScript runtime and package manager |
| `uv` | `uv` | Python and its packages |
| `uvx` | `uvx` | runs a Python tool without installing it |
| `git-lfs` | `git lfs` | keeps large files of a repository |
| `podman` | `podman` | runs containers |
| `podman-compose` | `podman-compose` | runs a compose file with podman |

### On a Mac only

| Package | Start it with | What it does |
|---|---|---|
| `cmake` | `cmake` | generates a C or C++ project's build |
| `ninja` | `ninja` | runs that build |
| `act` | `act` | runs GitHub Actions workflows on your machine |
| `actionlint` | `actionlint` | checks workflow files |

## Shell

| Variable | What it does |
|---|---|
| `GOPATH` | `~/go` |
| `PATH` | `~/go/bin` is added at the front and `~/.cargo/bin` at the end, so `go install` and `cargo install` give you commands |
| `GPG_TTY` | lets `gpg` ask for a passphrase in your terminal |

## Settings

The files and the 5-day wait are those of `runtime`: see [the wait for new releases](runtime.md#the-wait-for-new-releases) and [its settings](runtime.md#settings). `cargo`, `go` and `gem` have no such wait.

## Your own settings

Cargo, Go and Ruby read their own files, such as `~/.cargo/config.toml` and `~/.gemrc`, which the profile doesn't write. For the rest, see [`runtime`](runtime.md#your-own-settings).

## On a Mac and on a server

- `cmake`, `ninja`, `act` and `actionlint` are on a Mac only.
- In zsh on a Mac, the toolchain's programs, `~/.local/bin` and Homebrew's come before `~/go/bin`, so one of theirs wins over a program of the same name that `go install` put there. In bash, and on a server, `~/go/bin` is first.
- Containers work as [on `runtime`](runtime.md#on-a-mac-and-on-a-server).

## Left out

- `rustup`: the Rust tools come from the toolchain's pin, with no other toolchains or targets to add.
- A C compiler and linker, which Rust needs to build a program. On a Mac, Apple's command line tools have them.

## Versions

Versions move with the [toolchain's pin](../../toolchain.md#the-packages-versions), so they aren't listed here. On the machine, most tools say theirs with `--version`, or `go version`, and the path a command really is has it in its name:

```sh
readlink -f "$(command -v rustc)"
```
