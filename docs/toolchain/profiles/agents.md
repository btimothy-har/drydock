# agents

Three coding agents, for a machine where agents run. You sign in to each yourself.

| Package | Start it with | What it does |
|---|---|---|
| `omp` | `omp` | the omp coding agent |
| `pi-coding-agent` | `pi` | the Pi coding agent |
| `claude-code` | `claude` | Anthropic's coding agent; it isn't free software |

- **They can't update themselves.** You get newer ones with the [toolchain](../../toolchain.md#the-packages-versions). omp still tells you about new releases.
- Their settings are yours, where each agent keeps them.
- For the languages your projects need, add [`runtime`](runtime.md) or [`development`](development.md).
- To keep agents in workspaces, add Herdr with `--package herdr-core`. [`desk`](desk.md#herdr-on-a-mac) sets it up on a Mac.
