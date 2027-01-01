# runtime

`runtime` is what it takes to run other people's code: Node.js, Bun, uv for Python, and containers, with a wait before a new package release can be installed. Take it for a machine that runs things but where you don't build software; [`development`](development.md) holds all of it.

Every machine gets the tools of [`base`](base.md) as well.

## Tools

The first column is the package's name in nixpkgs.

| Package | Start it with | What it does |
|---|---|---|
| `nodejs` | `node`, `npx` | Node.js, the newest line |
| `pnpm` | `pnpm` | Node.js's package manager |
| `npm` | `npm` | is pnpm under npm's name, so that it holds to the wait below |
| `bun` | `bun` | a JavaScript runtime and package manager |
| `uv` | `uv` | Python and its packages |
| `uvx` | `uvx` | runs a Python tool without installing it |
| `git-lfs` | `git lfs` | keeps large files of a repository |
| `podman` | `podman` | runs containers |
| `podman-compose` | `podman-compose` | runs a compose file with podman |

## The wait for new releases

A package released less than 5 days ago isn't installed, which keeps most of what is published to do harm out.

| Command | Waits 5 days | Set by |
|---|---|---|
| `npm`, `pnpm` | yes | `pnpm_config_minimum_release_age` |
| `npx` | yes | `npm_config_min_release_age` |
| `bun` | yes | `~/.bunfig.toml` |
| `uv tool`, `uvx` | yes | `UV_EXCLUDE_NEWER`, set by the command itself |
| `uv pip` | yes | `~/.config/uv/uv.toml` |
| `uv add`, `uv sync`, `uv lock` | no | a limit there would be written into the project's lock file |

## Settings

Home Manager writes the files below, and they are read-only.

| File or variable | What it does |
|---|---|
| `~/.bunfig.toml` | bun's wait |
| `~/.config/uv/uv.toml` | `uv pip`'s wait |
| `~/.config/git/config` | sets up Git LFS |
| `BUN_INSTALL` | `~/.bun` |
| `PNPM_HOME` | `~/Library/pnpm` on a Mac, `~/.local/share/pnpm` on a server |
| `PATH` | what bun and pnpm install globally can be run by name |

## Your own settings

- A project's own files, such as its `bunfig.toml`, are yours.
- The variables can be set for one command, such as to take a newer release on purpose: `pnpm_config_minimum_release_age=0 pnpm add <package>`.
- `~/.bunfig.toml` and `~/.config/uv/uv.toml` have no place of yours beside them. See [`base`](base.md#your-own-settings) for the shell files.

## On a Mac and on a server

- On a Mac, containers run in a virtual machine: make it once with `podman machine init`, and start it with `podman machine start`. The profile sets `CONTAINERS_MACHINE_PROVIDER` to `applehv` for it.
- On a server, the containers of `admin` are apart from those of your apps, which each run under an account of their own.

## Left out

- Compilers and the other languages: [`development`](development.md).
- Docker: use `podman`.

## Versions

Versions move with the [toolchain's pin](../../toolchain.md#the-packages-versions), so they aren't listed here. On the machine, most tools say theirs with `--version`, and the path a command really is has it in its name:

```sh
readlink -f "$(command -v node)"
```
