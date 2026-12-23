# Always applied: the tools drydock and a person need on any machine, with no identity.
{
  config,
  lib,
  pkgs,
  isDarwin,
  ...
}:
let
  # 1Password's shell plugins (`op plugin init gh`) write this file; it is the person's own.
  opPlugins = ''
    [ -f "$HOME/.config/op/plugins.sh" ] && . "$HOME/.config/op/plugins.sh"
  '';
  # macOS's path_helper and Homebrew's shellenv put their folders first; this puts Nix back
  # in front, with Homebrew still on PATH after it.
  nixFirst = ''export PATH="${config.home.profileDirectory}/bin:$HOME/.local/bin:$PATH"'';
in
{
  home.packages =
    (with pkgs; [
      gh
      _1password-cli
      curl
      jq
      ripgrep
      fd
      fzf
      bat
      tree
      htop
      neovim
      tldr
    ])
    ++ lib.optionals isDarwin [ pkgs.opentofu ];

  programs.git = {
    enable = true;
    settings = {
      init.defaultBranch = "main";
      push.autoSetupRemote = true;
      merge.conflictstyle = "diff3";
      diff.colorMoved = "default";
    };
    # Home Manager sets gpg.format to openpgp for a stateVersion before 25.05; signing is left to
    # the machine's own ~/.gitconfig, such as the 1Password app's.
    signing.format = null;
  };
  programs.delta = {
    enable = true;
    enableGitIntegration = true;
    options = {
      navigate = true;
      line-numbers = true;
    };
  };
  programs.tmux.enable = true;
  programs.zoxide.enable = true;

  # Both shells are set up; the login shell stays the one the system gives.
  programs.bash = {
    enable = true;
    initExtra = opPlugins;
  };
  programs.zsh = {
    enable = true;
    initContent = lib.mkMerge [
      opPlugins
      (lib.mkIf isDarwin (
        lib.mkAfter ''
          [[ -x /opt/homebrew/bin/brew ]] && eval "$(/opt/homebrew/bin/brew shellenv)"
          ${nixFirst}
        ''
      ))
    ];
  };
  # `zsh -c` never reaches .zshrc, so .zshenv puts the Nix profile first; a PATH that already
  # holds it is left alone, so a venv or a dev shell still comes first. A login shell's
  # /etc/zprofile (path_helper) then reorders PATH, so .zprofile puts it first again.
  programs.zsh.envExtra = lib.mkIf isDarwin ''
    typeset -U path
    [[ ":$PATH:" == *":${config.home.profileDirectory}/bin:"* ]] || ${nixFirst}
  '';
  programs.zsh.profileExtra = lib.mkIf isDarwin ''
    typeset -U path
    ${nixFirst}
  '';
}
