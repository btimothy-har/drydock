# A machine where coding agents run. None of them can update itself from the Nix store. The
# Claude Code and Pi packages switch off their own updater and version check, so nothing here
# writes a file of the person's. omp keeps its startup notice of a newer release, which only the
# person's own omp setting can turn off. They come from the faster channel of nixpkgs-agents.
{ agents, ... }:
{
  home.packages = with agents; [
    omp
    pi-coding-agent
    claude-code
  ];
}
