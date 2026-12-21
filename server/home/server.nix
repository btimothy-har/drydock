{ pkgs, ... }:

{
  home.stateVersion = "24.05";

  # cloudflared runs the tunnel; op reads the secrets of the apps. The apps' container tools are
  # the shared profile and registry files `drydock-server apply` installs, not this user's.
  home.packages = [
    pkgs.cloudflared
    pkgs._1password-cli
  ];
}
