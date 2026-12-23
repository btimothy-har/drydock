# A machine where coding agents run. None of them can update itself from the Nix store, and the
# Claude Code package switches its own updater off. Pi's check for a newer version is switched
# off by its environment variable, so that no file of the person's is written. omp keeps its
# startup notice of a newer release, which only the person's own omp setting can turn off.
{ pkgs, ... }:
{
  home.packages = with pkgs; [
    omp
    pi-coding-agent
    claude-code
  ];

  home.sessionVariables.PI_SKIP_VERSION_CHECK = "1";
}
