# runtime

For a machine that runs code but where you don't build software. [`development`](development.md) holds all of it.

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

**A package released less than 5 days ago isn't installed,** which keeps out most harmful ones. This holds for `npm`, `pnpm`, `npx`, `bun`, `uvx`, `uv tool` and `uv pip`. It doesn't hold for `uv add`, `uv sync` and `uv lock`.

To take a newer release on purpose:

```sh
pnpm_config_minimum_release_age=0 pnpm add <package>
```

## Containers

On a Mac, containers run in a virtual machine. Make it once with `podman machine init`, and start it with `podman machine start`. There is no Docker: use `podman`.

On a server, these are for the containers of `admin`. Your apps have `podman` and `podman-compose` without this profile.
