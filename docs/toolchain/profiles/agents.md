# agents

`agents` brings three coding agents: omp, Pi and Claude Code. Take it for a machine where agents run; their accounts and keys are yours to set up.

Every machine gets the tools of [`base`](base.md) as well.

## Tools

The first column is the package's name in nixpkgs.

| Package | Start it with | What it does |
|---|---|---|
| `omp` | `omp` | the omp coding agent |
| `pi-coding-agent` | `pi` | the Pi coding agent |
| `claude-code` | `claude` | Anthropic's coding agent; it isn't free software |

## Settings

The profile writes no file: each agent's settings stay yours, where the agent keeps them.

## Updates

None of them can update itself. They move with the pin of [a second, faster nixpkgs](../../toolchain.md#the-packages-versions), so a new version reaches a machine at its next switch.

- Claude Code and Pi have their own update check turned off.
- omp still says when a newer release is out. Only your own omp settings can turn that off.

## Your own settings

Wherever each agent reads them; the profile touches none.

## On a Mac and on a server

The same on both.

## Left out

- A language runtime for the agents' projects: [`runtime`](runtime.md) or [`development`](development.md).
- [Herdr](desk.md#herdr-on-a-mac), which keeps agents in workspaces: add it with `--package herdr-core`.

## Versions

Versions aren't listed here, as they change often. On the machine:

```sh
omp --version
pi --version
claude --version
```
