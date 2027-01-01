# Profiles

A machine's toolchain is `base` and the profiles you give it. Each has a page with its tools, its settings and where yours go.

| Profile | Take it for |
|---|---|
| [`base`](profiles/base.md) | always on: git, the GitHub and 1Password clients, search and file tools, bash and zsh |
| [`identity`](profiles/identity.md) | git's name and email, as on your Mac |
| [`runtime`](profiles/runtime.md) | running code: Node.js, Bun, uv and containers |
| [`development`](profiles/development.md) | building software: everything of `runtime`, and Go, Rust, Ruby and build tools |
| [`agents`](profiles/agents.md) | the coding agents omp, Pi and Claude Code |
| [`desk`](profiles/desk.md) | working in a terminal: prompt, file manager, git screen, pager, fonts |
| [`private`](profiles/private.md) | logging in to your Mac with ssh over your tailnet |

`--package <name>` adds any other package from [nixpkgs](https://search.nixos.org/packages) by its attribute name. Unfree packages, marked so on that page, aren't allowed. Some tools are in no profile, such as herdr-core: add them with `--package`, as in `--package herdr-core`.

Everything a toolchain holds is readable by every account on its machine.
