# base

`base` is the set every machine with a toolchain has: git, the GitHub and 1Password clients, search and file tools, and bash and zsh set up to use them. There is nothing to choose: a server and your Mac always get it.

## Tools

The first column is the package's name in nixpkgs.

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

## Shell

Both bash and zsh are set up, and your login shell stays the one the system gives.

- Both load the completions and `zoxide`.
- On a Mac, both complete [drydock's own commands](../../setup/install.md#completion-with-tab) with Tab.
- Both keep history. zsh keeps 10,000 lines, shares them between open shells, and leaves out a line that repeats the one before or starts with a space.
- Both load `~/.config/op/plugins.sh` if it is there. `op plugin init gh` writes that file and lets the GitHub client take its token from 1Password.
- Both read [your own lines](#your-own-settings) last.
- On a Mac, zsh puts the toolchain's programs and `~/.local/bin` first on your `PATH`, before macOS's and Homebrew's. Homebrew stays on it. A `zsh -c` leaves a `PATH` that already has them as it is.

## Settings

Home Manager writes the files below and the shells' own files, and they are read-only: each switch writes them again. A file of yours that was already there is kept beside it, with `.backup` added to its name.

### git

`~/.config/git/config`, with no name or email: those come with [`identity`](identity.md).

| Setting | What you notice |
|---|---|
| `init.defaultBranch = main` | a new repository starts on `main` |
| `push.autoSetupRemote = true` | the first `git push` of a branch needs no `--set-upstream` |
| `merge.conflictstyle = diff3` | a conflict also shows what both sides started from |
| `diff.colorMoved = default` | moved lines have colours of their own |
| delta's `line-numbers` | diffs have line numbers |
| delta's `navigate` | in `less`, `n` and `N` jump from file to file of a long diff |

Commits aren't signed unless you set that up.

## Your own settings

For git and delta, use `~/.gitconfig`: git reads it after the profile's file, so what it says wins.

### Your own shell lines

Put your aliases, variables and `PATH` in **`~/.config/drydock/shell.sh`**. It is one file for zsh and bash, so write it in what both understand.

- Every new interactive shell reads it, a login shell or not, after everything the profiles set. So what it says wins.
- macOS's own `/bin/bash` reads it too. That one is too old for the rest of the profiles' bash setup: it gets their aliases and your file, and no completion, prompt or shell functions.
- A script, `zsh -c` and `bash -c` don't read it.
- A switch makes it, holding only a comment, when nothing is there. It never changes or removes a file or a link that is there. Without the file, the shells start as they would.
- Don't put a token or a key in it: keep that in 1Password and use it through `op`.

The shell files, such as `~/.zshrc`, `~/.bashrc` and `~/.profile`, are read-only, so your lines don't go there. A `~/.zshrc` you had before is kept as `~/.zshrc.backup` and isn't read: move what you want from it into `shell.sh`. Besides `shell.sh`, the shells load `~/.config/op/plugins.sh`.

## On a Mac and on a server

- OpenTofu is on a Mac only.
- Only a Mac's zsh reorders the `PATH`.
- Each machine [cleans its Nix store](../clean-up.md#cleaning-the-nix-store) once a week: a Mac for your account, a server for the whole machine.

## Left out

- A name and email for git: [`identity`](identity.md).
- Commit signing: see [identity](identity.md#signing-commits).
- `fzf`'s key bindings in the shell, and an `EDITOR`.

## Versions

Versions move with the [toolchain's pin](../../toolchain.md#the-packages-versions), so they aren't listed here. On the machine, most tools say theirs with `--version`, and the path a command really is has it in its name:

```sh
readlink -f "$(command -v git)"
```
