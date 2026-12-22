# Languages and build tools, each package manager held to releases at least 5 days old.
{
  lib,
  pkgs,
  isDarwin,
  ...
}:
let
  # uv takes the 5-day limit for tools only: set for project commands, it is written into the
  # project's uv.lock and breaks `uv sync --locked` for anyone without it. `uv pip` reads it from
  # uv.toml.
  shellInit = ''
    uv() {
      if [ "$1" = tool ]; then UV_EXCLUDE_NEWER="5 days" command uv "$@"; else command uv "$@"; fi
    }
    uvx() { UV_EXCLUDE_NEWER="5 days" command uvx "$@"; }
    GPG_TTY=$(tty)
    export GPG_TTY
    case ":$PATH:" in *":$HOME/.cargo/bin:"*) ;; *) PATH="$PATH:$HOME/.cargo/bin" ;; esac
    export PATH="$GOPATH/bin:$BUN_INSTALL/bin:$PNPM_HOME/bin:$PNPM_HOME:$PATH"
  '';
in
{
  home.packages =
    (with pkgs; [
      nodejs_latest
      # npm is pnpm, which honours the release-age limit below.
      (lib.hiPrio (writeShellScriptBin "npm" ''exec ${pnpm}/bin/pnpm "$@"''))
      pnpm
      bun
      uv
      go
      rustc
      cargo
      clippy
      rustfmt
      rust-analyzer
      ruby
      postgresql
      gnupg
      git-lfs
      lazygit
      podman
      podman-compose
      tlaplus
      universal-ctags
      overmind
      ruff
    ])
    ++ lib.optionals isDarwin (
      with pkgs;
      [
        pinentry_mac
        cmake
        ninja
        act
        actionlint
        wget
        ssh-copy-id
      ]
    )
    ++ lib.optionals (!isDarwin) [ pkgs.herdr-core ];

  programs.git.lfs.enable = true;

  # Environment variables and a bunfig Home Manager owns, rather than files the tools rewrite.
  home.sessionVariables = {
    npm_config_min_release_age = "5"; # days
    pnpm_config_minimum_release_age = "7200"; # minutes
    GOPATH = "$HOME/go";
    BUN_INSTALL = "$HOME/.bun";
    PNPM_HOME = if isDarwin then "$HOME/Library/pnpm" else "$HOME/.local/share/pnpm";
  }
  # nixpkgs' podman picks libkrun on Apple silicon; the machine here is applehv.
  // lib.optionalAttrs isDarwin { CONTAINERS_MACHINE_PROVIDER = "applehv"; };
  home.file.".bunfig.toml".text = ''
    [install]
    minimumReleaseAge = "5d"
  '';
  xdg.configFile."uv/uv.toml".text = ''
    [pip]
    exclude-newer = "5 days"
  '';

  programs.bash.initExtra = shellInit;
  programs.zsh.initContent = shellInit;
}
