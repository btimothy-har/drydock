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
  # The one file of a person's own that both shells read. It comes after everything a profile
  # adds to .zshrc or .bashrc, mkAfter's lines and the integrations included, so it wins.
  shellFile = "${config.home.homeDirectory}/.config/drydock/shell.sh";
  readShellFile = lib.mkOrder 3000 ''
    if [ -f "$HOME/.config/drydock/shell.sh" ]; then . "$HOME/.config/drydock/shell.sh"; fi
  '';
  # Tab for drydock's own commands, which only a Mac runs. After the shells' completions and PATH
  # are set up, and before the person's file. Whatever drydock does, the shell starts silently.
  drydockCompletion =
    shell:
    lib.mkIf isDarwin (
      lib.mkOrder 2000 ''
        if drydock_words=$(drydock completion ${shell} 2>/dev/null); then eval "$drydock_words" 2>/dev/null; fi; unset drydock_words
      ''
    );
  # macOS's /bin/bash, 3.2, cannot parse the completion block Home Manager puts first in the rest
  # of .bashrc (order 100) and stops reading there, so it reads the person's file and stops first.
  oldBash = lib.mkOrder 50 ''
    if [ "''${BASH_VERSINFO[0]}" -lt 4 ]; then
      if [ -f "$HOME/.config/drydock/shell.sh" ]; then . "$HOME/.config/drydock/shell.sh"; fi
      return
    fi
  '';
  newShellFile = pkgs.writeText "shell.sh" ''
    # Your own shell lines: aliases, variables, PATH. Every new interactive zsh and bash reads
    # this file last, so what it says wins over the toolchain's settings. Scripts don't read it.
    # Don't put a token or a key here: keep it in 1Password and use it through op.
    # drydock made this file because there was none, and never changes it.
  '';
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
      tldr
      wget
      ssh-copy-id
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
  programs.zoxide.enable = true;

  # Both shells are set up; the login shell stays the one the system gives.
  programs.bash = {
    enable = true;
    initExtra = lib.mkMerge [
      oldBash
      opPlugins
      (drydockCompletion "bash")
      readShellFile
    ];
  };
  programs.zsh = {
    enable = true;
    initContent = lib.mkMerge [
      opPlugins
      (drydockCompletion "zsh")
      (lib.mkIf isDarwin (
        lib.mkAfter ''
          [[ -x /opt/homebrew/bin/brew ]] && eval "$(/opt/homebrew/bin/brew shellenv)"
          ${nixFirst}
        ''
      ))
      readShellFile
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

  # Made only when nothing is there: a file or a link of the person's, dangling too, is left as it
  # is, and noclobber keeps the write from replacing one that appears meanwhile. Failing to make it
  # never fails the switch.
  home.activation.drydockShellFile = lib.hm.dag.entryAfter [ "linkGeneration" ] ''
    if [ ! -e "${shellFile}" ] && [ ! -L "${shellFile}" ]; then
      run mkdir -p "${dirOf shellFile}" &&
        run /bin/sh -c 'umask 077; set -C; cat "$1" >"$2"' sh ${newShellFile} "${shellFile}" ||
        warnEcho "drydock: could not make ${shellFile}"
    fi
  '';

  # Once a week, a Mac loses toolchain versions older than 30 days and what nothing in its Nix
  # store uses. It runs Nix's own programs, not Home Manager's nix.gc, which brings a second Nix.
  # A calendar time the Mac slept through runs on wake.
  launchd.agents = lib.mkIf isDarwin {
    drydock-store-clean-up = {
      enable = true;
      config = {
        ProgramArguments = [
          "/bin/bash"
          "${../shared/store-clean-up.sh}"
          "${config.home.homeDirectory}/.local/state/drydock/store"
          "/nix/var/nix/profiles/default/bin"
        ];
        StartCalendarInterval = {
          Weekday = 0;
          Hour = 4;
          Minute = 30;
        };
        ProcessType = "Background";
      };
    };
  };
}
