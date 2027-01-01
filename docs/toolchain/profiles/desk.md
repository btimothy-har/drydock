# desk

For the machine you sit at and work in a terminal on: your Mac, or a server you work on by hand.

| Package | Start it with | What it does |
|---|---|---|
| `starship` | runs by itself | draws the shell prompt |
| `carapace` | Tab | completes commands and their flags in bash and zsh |
| `yazi` | `y` | a file manager in the terminal, which previews PDFs too |
| `lazygit` | `lg` | git on one screen: changes, branches, commits |
| `lsd` | `ls` | lists files, with colours and icons |
| `ov` | `ov <file>` | a pager: scrolls and searches text |
| `vim` | `vim`, `vi` | the editor, with `vim-airline` for its status line and `fzf.vim` to search from inside it |
| `ffmpegthumbnailer` | `ffmpegthumbnailer` | makes a picture of a frame of a video |
| `p7zip` | `7z` | packs and unpacks archives |
| `imagemagick` | `magick` | converts and edits pictures |
| `yubikey-manager` | `ykman` | sets up a YubiKey |
| `ookla-speedtest` | `speedtest` | measures your connection's speed; it isn't free software, and asks you to accept Ookla's licence |

### On a Mac only

Fonts. The Nerd Fonts and Maple Mono NF have the icons that the prompt, `ls`, lazygit and yazi draw. Set one in your terminal, also for a server with `desk`.

| Package | Font |
|---|---|
| `nerd-fonts-0xproto` | 0xProto, the one Ghostty is set to |
| `nerd-fonts-atkynson-mono` | Atkynson Mono |
| `nerd-fonts-blex-mono` | Blex Mono (IBM Plex Mono) |
| `nerd-fonts-commit-mono` | Commit Mono |
| `nerd-fonts-departure-mono` | Departure Mono |
| `nerd-fonts-fira-code` | Fira Code |
| `nerd-fonts-geist-mono` | Geist Mono |
| `nerd-fonts-intone-mono` | Intone Mono |
| `nerd-fonts-jetbrains-mono` | JetBrains Mono |
| `nerd-fonts-monaspace` | Monaspace |
| `nerd-fonts-symbols-only` | the icons alone |
| `nerd-fonts-victor-mono` | Victor Mono |
| `Iosevka-bin` | Iosevka |
| `MapleMono-NF` | Maple Mono NF |
| `cascadia-code` | Cascadia Code |
| `source-code-pro` | Source Code Pro |

## What you type

| You type | What happens |
|---|---|
| `ls` | `lsd`: names only in your home folder, a long list anywhere else |
| `cat` | `bat`, which shows the file with colours until you press `q`. `command cat` is the plain one |
| `y` | yazi. Leave with `q`, and your shell is in the folder you were looking at; `Q` stays where you were |
| `lg` | lazygit |
| `:Files`, `:Rg`, `:Buffers` in vim | search files, their text and open buffers |

## Keys

In `ov`, which also shows git's diffs, and in yazi, `,` and `.` page up and down, and `<` and `>` go to the top and bottom. `Ctrl+h` in `ov` lists its other keys.

In yazi, `e` chooses how to open a file, and `Alt+.` shows hidden files. `Enter` does nothing.

### Ghostty, on a Mac

Install the app yourself; the profile sets it up. `Cmd+1` to `Cmd+9` go to a tab.

### Herdr, on a Mac

Add it with `--package herdr-core`; the profile sets it up. Press `Ctrl+b`, then `n` for a new workspace, `w` to pick one, `t` for a new tab, or `1` to `9` to go to one.

## Your own settings

| For | Put them in |
|---|---|
| Ghostty | `~/.config/ghostty/local` |
| git and its diffs | `~/.gitconfig` |
| vim | a file under `~/.vim/plugin/`; `~/.vimrc` isn't read |
| yazi | `~/.config/yazi/init.lua` |
| aliases | [`~/.config/drydock/shell.sh`](base.md#your-own-shell-lines) |

yazi and lazygit open files in VS Code, which needs its `code` command on your `PATH`.
