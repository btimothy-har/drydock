# desk

`desk` is for the machine you sit at and work in a terminal on: a prompt, a file manager, a git screen, a pager, and on a Mac the fonts and terminal settings to go with them. Take it for your Mac, or for a server you work on by hand; a server that only runs apps doesn't need it.

Every machine gets the tools of `base` as well.

## Tools

The first column is the package's name in nixpkgs.

| Package | Start it with | What it does |
|---|---|---|
| `starship` | runs by itself | draws the shell prompt |
| `carapace` | Tab | completes commands and their flags in bash and zsh |
| `yazi` | `y` | a file manager in the terminal |
| `lazygit` | `lg` | git on one screen: changes, branches, commits |
| `lsd` | `ls` | lists files, with colours and icons |
| `ov` | `ov <file>` | a pager: scrolls and searches text |
| `vim` | `vim`, `vi` | the editor, with `vim-airline` for its status line and `fzf.vim` to search from inside it |
| `ffmpegthumbnailer` | `ffmpegthumbnailer` | makes a picture of a frame of a video |
| `p7zip` | `7z` | packs and unpacks archives |
| `poppler-glib` | no command | the Poppler libraries for reading PDF files; yazi brings the Poppler programs it previews PDFs with itself |
| `imagemagick` | `magick` | converts and edits pictures |
| `yubikey-manager` | `ykman` | sets up a YubiKey |
| `ookla-speedtest` | `speedtest` | measures your connection's speed; it isn't free software, and asks you to accept Ookla's licence |

### On a Mac only

Fonts, in `~/Library/Fonts/HomeManager`. The Nerd Fonts, and Maple Mono NF, carry the icons that `ls`, lazygit, yazi and the prompt draw.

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

## Shell

These hold in bash and in zsh.

| You type | What happens |
|---|---|
| `ls` | in your home folder, `lsd`: names only. Anywhere else, `lsd -l`: one file a line, with size, date, owner and permissions. With arguments, `lsd` with those arguments |
| `cat` | `bat`, which shows the file with colours in `ov`. It stays open, also for a short file, until you press `q` or `Escape`. `command cat` is the plain one |
| `y` | yazi. Leaving with `q` moves your shell to the folder you were looking at, and `Q` doesn't |
| `lg` | lazygit. If you switched to another repository in it, your shell ends up there |

`BAT_PAGER` is `ov`, so `bat` pages with `ov` too.

## Settings

Home Manager writes the files below, and they are read-only: each switch writes them again. A file of yours that was already there is kept beside it, with `.backup` added to its name.

### Prompt

`~/.config/starship.toml`. Two lines: `user@host`, the folder and git's branch and state, then the character you type after.

- The folder is shown short: its own name in full, and one letter for each folder above it.
- User and host are always shown.
- On the right, in zsh: the exit code of a command that failed, and the versions of Python, Node.js, Go and Rust where the folder uses them. bash shows nothing on the right.
- The time a command took and a project's package version are left off.
- starship waits one second for a command it runs for the prompt.

### Git

`desk` changes two things about the `delta` that `base` sets up, in `~/.config/git/config`: it colours code with the `base16` theme, and pages through `ov`. So the keys of `ov` below work in `git diff` and `git log -p`.

### ov

`~/.config/ov/config.yaml`. Long lines wrap. The keys follow lazygit's: `,` and `.` page, `<` and `>` go to the ends.

| To | Keys |
|---|---|
| leave | `q`, `Escape` |
| cancel | `Ctrl+c` |
| one line up | `Up`, `k` |
| one line down | `Down`, `j`, `Enter` |
| page up | `,`, `PageUp`, `Ctrl+b` |
| page down | `.`, `PageDown`, `Ctrl+v` |
| half a page up, down | `Ctrl+u`, `Ctrl+d` |
| top | `<`, `g`, `Home` |
| bottom | `>`, `G`, `End` |
| search forward, back | `/`, `?` |
| next, previous match | `n`, `N` |
| go to a line | `:` |
| line numbers on or off | `#` |
| set where a match lands | `J` |
| mark by number | `'` |
| next, previous mark | `]`, `[` |
| colour several words | `Alt+.` |
| set the column delimiter | `Alt+,` |
| next, previous file | `}`, `{` |
| help | `Ctrl+h` |

### lsd

`~/.config/lsd/config.yaml`:

- The long listing has name, size, date, user and permissions, in that order.
- Folders come first, and files are sorted by extension.
- Dates are relative, such as "2 days ago".
- A folder's size is that of everything in it.
- Where a link points isn't shown.
- Colours are always on, also into a pipe.

### yazi

`~/.config/yazi/yazi.toml`, `keymap.toml` and `theme.toml`.

- The three columns are 2, 2 and 4 parts wide, so the preview has half.
- Hidden files are not shown. Folders come first, files are sorted by extension, and each line shows the size.
- Files are coloured by type.
- A text file opens in `bat` ("View with bat"), and `e` offers VS Code as well ("Edit with VS Code"), which runs `code`.

| To | Keys |
|---|---|
| show or hide hidden files | `Alt+.` |
| choose how to open a file | `e` |
| page up, down | `,` and `.` |
| top, bottom | `<` and `>` |

`Enter` does nothing, so that you don't open a file by accident. yazi's other keys are its own.

### lazygit

`~/.config/lazygit/config.yml` on a server, `~/Library/Application Support/lazygit/config.yml` on a Mac.

- Diffs are shown through `delta`.
- It fetches and refreshes by itself, and takes `main` and `master` as main branches.
- It opens files in VS Code.
- The file tree and the command log are shown, and a scroll moves 5 lines.
- The active panel's border is green and bold, and the selected line is grey.
- Started outside a repository, it doesn't ask to make one.
- It draws Nerd Font icons.

### vim

The settings are built into the `vim` command: syntax colours, indentation by file type, 4 spaces for a tab, search that highlights as you type, line numbers, the cursor's position, and a status line that is always there.

`:Files`, `:Rg` and `:Buffers` search files, their text and open buffers.

### Ghostty, on a Mac

`~/.config/ghostty/config`. The profile sets Ghostty up, but doesn't install it.

- Font 0xProto Nerd Font Mono, size 14, with a block cursor.
- 10 points of padding, a grey line between splits, and the splits you aren't in dimmed.
- The Option key acts as Alt.
- Ghostty quits when its last window closes.

| Keys | What they do |
|---|---|
| `Cmd+1` to `Cmd+9` | go to that tab |
| `Cmd+.` | send `Alt+.` to the program, which yazi and `ov` use |
| `Shift+Enter` | send `Shift+Enter` to the program, so it can tell it from `Enter` |

### Herdr, on a Mac

`~/.config/herdr/config.toml`. Herdr keeps coding agents in workspaces and tabs. The profile sets it up, but doesn't install it.

Press `Ctrl+b`, then:

| Keys | What they do |
|---|---|
| `n` | new workspace |
| `w` | pick a workspace |
| `Shift+Left`, `Shift+Right` | previous, next workspace |
| `Shift+1` to `Shift+9` | go to that workspace |
| `t` | new tab, without asking for a name |
| `Left`, `Right` | previous, next tab |
| `1` to `9` | go to that tab |

Splitting has no keys. It takes the terminal's colours, lists agents by priority, shows its own notices after 5 seconds, makes no sound, and skips its first-run screens.

## Your own settings

| For | Put them in |
|---|---|
| Ghostty | `~/.config/ghostty/theme` and `~/.config/ghostty/local`. Ghostty reads both after the profile's settings, so yours win, and `local` wins over `theme` |
| git and delta | `~/.gitconfig`, which wins over the profile's file |
| vim | a file under `~/.vim/plugin/`. `~/.vimrc` is not read |
| yazi | `~/.config/yazi/init.lua`, for what yazi can set from Lua |

The other files above have no place of yours beside them.

The shell files, such as `~/.zshrc` and `~/.bashrc`, are read-only too, and the profile reads no file of yours for aliases or variables. zsh itself reads `~/.zlogin` in a login shell, such as a new terminal window on a Mac, and the toolchain doesn't write that one.

## On a Mac and on a server

- The fonts, Ghostty's file and Herdr's file are on a Mac only.
- On a server the icons are drawn by the terminal you connect from, so give that one a Nerd Font.
- A server's login shell is bash, so the prompt there has no right side.

## Left out

- The apps: Ghostty, Herdr and VS Code. Install them yourself. Without `code` on your `PATH`, editing from yazi or lazygit fails.
- `EDITOR`: the profile doesn't set it.

## Versions

Versions move with the [toolchain's pin](../../toolchain.md#the-packages-versions), so they aren't listed here. On the machine, most tools say theirs with `--version`, and the path a command really is has it in its name:

```sh
readlink -f "$(command -v lsd)"
```
