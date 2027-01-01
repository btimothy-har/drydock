# Profiles

A machine has `base` and the profiles you [give it](../toolchain.md). Each has a page with its tools and settings.

| Profile | Take it for |
|---|---|
| [`base`](profiles/base.md) | always there: git, the GitHub and 1Password clients, search and file tools, bash and zsh |
| [`identity`](profiles/identity.md) | git's name and email, as on your Mac |
| [`runtime`](profiles/runtime.md) | running code: Node.js, Bun, uv and containers |
| [`development`](profiles/development.md) | building software: everything of `runtime`, and Go, Rust, Ruby and build tools |
| [`agents`](profiles/agents.md) | the coding agents omp, Pi and Claude Code |
| [`desk`](profiles/desk.md) | working in a terminal: prompt, file manager, git screen, pager, fonts |
| [`private`](profiles/private.md) | logging in to your Mac with ssh over your tailnet |

The settings files a profile writes are read-only. Your own settings go where the profile's page says. A file you had before is kept beside it as `.backup`.
