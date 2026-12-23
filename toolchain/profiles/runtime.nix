# A machine that runs things: the language runtimes and containers, with the same release-age
# limits as development.
{ ... }:
{
  imports = [ ../shared/runtime-tools.nix ];
}
