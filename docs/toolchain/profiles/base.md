# base

What every machine with a toolchain has.

| Package | Start it with | What it does |
|---|---|---|
| `git` | `git` | version control |
| `delta` | through `git diff`, `git log`, `git show` | shows diffs with colours and line numbers |
| `gh` | `gh` | GitHub from the command line |
| `1password-cli` | `op` | 1Password from the command line; it isn't free software |
| `curl` | `curl` | fetches from web addresses |
| `wget` | `wget` | downloads files |
| `jq` | `jq` | reads and changes JSON |
| `ripgrep` | `rg` | searches the text of files |
| `fd` | `fd` | finds files by name |
| `fzf` | `fzf` | picks from a list as you type |
| `bat` | `bat` | shows a file with colours |
| `tree` | `tree` | draws a folder and what is in it |
| `htop` | `htop` | shows what is running |
| `tldr` | `tldr <command>` | short examples of a command |
| `zoxide` | `z`, `zi` | goes to a folder you have been in, by part of its name |
| `ssh-copy-id` | `ssh-copy-id` | puts your public key on another machine |
| `zsh` | `zsh` | the zsh shell |
| `nix-zsh-completions` | Tab, in zsh | completes Nix's commands |
| `bash-interactive` | `bash` | the bash shell |

### On a Mac only

| Package | Start it with | What it does |
|---|---|---|
| `opentofu` | `tofu` | OpenTofu, which drydock needs on your Mac |

## What you notice

- In a diff of git, `n` and `N` jump from file to file, and a conflict also shows what both sides started from.
- The first `git push` of a branch needs no `--set-upstream`, and a new repository starts on `main`.
- zsh shares its history between open shells, and leaves out a line that starts with a space.
- After `op plugin init gh`, the GitHub client takes its token from 1Password.
- On a Mac, Tab completes drydock's commands and flags.
- On a Mac, the toolchain's programs come before macOS's and Homebrew's of the same name.

## Your own shell lines

Put your aliases, variables and `PATH` in **`~/.config/drydock/shell.sh`**. The first switch makes it, if you haven't. Both zsh and bash read it in every new terminal, after everything else, so what it says wins. Scripts don't read it. Your other shell files, such as `~/.zshrc`, are read-only.

**Don't put a token or a key in it:** keep that in 1Password and use it through `op`.

For git, put your own settings in `~/.gitconfig`. They win over the profile's.
