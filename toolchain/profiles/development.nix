# Languages and build tools. npm, pnpm, bun, uv's tools and uv pip take only releases at least
# 5 days old; cargo, go and gem have no such limit.
{
  lib,
  pkgs,
  isDarwin,
  ...
}:
let
  pnpmHome = if isDarwin then "$HOME/Library/pnpm" else "$HOME/.local/share/pnpm";
  # Literal folders, not the session variables, so a shell that lacks them gets no empty entry.
  shellInit = ''
    GPG_TTY=$(tty)
    export GPG_TTY
    case ":$PATH:" in *":$HOME/.cargo/bin:"*) ;; *) PATH="$PATH:$HOME/.cargo/bin" ;; esac
    export PATH="$HOME/go/bin:$HOME/.bun/bin:${pnpmHome}/bin:${pnpmHome}:$PATH"
  '';
in
{
  home.packages =
    (with pkgs; [
      nodejs_latest
      # npm is pnpm, which honours the release-age limit below.
      (lib.hiPrio (writeShellScriptBin "npm" ''exec ${pnpm}/bin/pnpm "$@"''))
      # uv takes the 5-day limit for tools only: set for project commands, it is written into the
      # project's uv.lock and breaks `uv sync --locked` for anyone without it. `uv pip` reads it
      # from uv.toml.
      (lib.hiPrio (
        writeShellScriptBin "uv" ''
          if [ "''${1-}" = tool ]; then export UV_EXCLUDE_NEWER="5 days"; fi
          exec ${uv}/bin/uv "$@"
        ''
      ))
      (lib.hiPrio (writeShellScriptBin "uvx" ''UV_EXCLUDE_NEWER="5 days" exec ${uv}/bin/uvx "$@"''))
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
    PNPM_HOME = pnpmHome;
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
