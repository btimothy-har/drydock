# development

For a machine you build software on. It holds everything of [`runtime`](runtime.md), with its [wait for new releases](runtime.md#the-wait-for-new-releases). `cargo`, `go` and `gem` have no such wait.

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

## What to know

- What `go install` and `cargo install` make is on your `PATH`.
- Rust needs a C compiler to build a program, which the profile doesn't bring. On a Mac, run `xcode-select --install`.
- There is no `rustup`, so no other Rust versions or targets.
