# Languages and build tools, with the runtimes and containers of the profile runtime, which come
# from the file both share. cargo, go and gem have no release-age limit.
{
  lib,
  pkgs,
  isDarwin,
  ...
}:
let
  # Literal folders, not the session variables, so a shell that lacks them gets no empty entry.
  shellInit = ''
    GPG_TTY=$(tty)
    export GPG_TTY
    case ":$PATH:" in *":$HOME/.cargo/bin:"*) ;; *) PATH="$PATH:$HOME/.cargo/bin" ;; esac
    export PATH="$HOME/go/bin:$PATH"
  '';
in
{
  imports = [ ../shared/runtime-tools.nix ];

  home.packages =
    (with pkgs; [
      go
      rustc
      cargo
      clippy
      rustfmt
      rust-analyzer
      ruby
      gnupg
      tlaplus
      universal-ctags
      overmind
    ])
    ++ lib.optionals isDarwin (
      with pkgs;
      [
        cmake
        ninja
        act
        actionlint
      ]
    );

  home.sessionVariables.GOPATH = "$HOME/go";

  programs.bash.initExtra = shellInit;
  programs.zsh.initContent = shellInit;
}
