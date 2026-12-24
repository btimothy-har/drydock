{
  description = "The toolchain drydock puts on a machine";

  # nixpkgs and Home Manager are server/flake.nix's inputs, locked at the same revisions.
  # nixpkgs-agents is the toolchain's own: the coding agents of the agents profile come from a
  # channel that moves faster, so they know new models sooner.
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    nixpkgs-agents.url = "github:NixOS/nixpkgs/nixos-unstable-small";
    home-manager = {
      url = "github:nix-community/home-manager/master";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  # Pure: every value comes from machine/values.json, which whoever runs toolchain.sh writes over
  # the default. Version 1 holds: version, user, home, profiles (names of files in profiles/),
  # packages (nixpkgs attribute paths) and private ({address, port (2222 if left out), forwards
  # ([] if left out)} or null).
  outputs =
    {
      nixpkgs,
      nixpkgs-agents,
      home-manager,
      ...
    }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
      ];
      values = builtins.fromJSON (builtins.readFile ./machine/values.json);
      profile =
        name:
        if builtins.readDir ./profiles ? "${name}.nix" then
          ./profiles/${name}.nix
        else
          throw ''unknown profile "${name}"'';
      profiles =
        if values.version != 1 then
          throw "values.json version ${toString values.version}: only 1 is known"
        else
          [ "base" ] ++ values.profiles;
    in
    {
      packages = nixpkgs.lib.genAttrs systems (s: {
        home-manager = home-manager.packages.${s}.default;
      });

      homeConfigurations = builtins.listToAttrs (
        map (s: {
          name = "toolchain@${s}";
          value = home-manager.lib.homeManagerConfiguration {
            pkgs = import nixpkgs {
              system = s;
              config.allowUnfreePredicate =
                pkg:
                builtins.elem (nixpkgs.lib.getName pkg) [
                  "1password-cli"
                  "claude-code"
                  "ookla-speedtest"
                ];
            };
            # Special arguments rather than pkgs, so a profile may choose its shape by them.
            extraSpecialArgs = {
              inherit values;
              isDarwin = s == "aarch64-darwin";
              agents = import nixpkgs-agents {
                system = s;
                config.allowUnfreePredicate = pkg: nixpkgs.lib.getName pkg == "claude-code";
              };
            };
            modules = [
              (
                { lib, pkgs, ... }:
                {
                  home.username = values.user;
                  home.homeDirectory = values.home;
                  home.stateVersion = "24.05";
                  home.packages = map (
                    name: lib.attrByPath (lib.splitString "." name) (throw ''package "${name}" is not in nixpkgs'') pkgs
                  ) values.packages;
                }
              )
            ]
            ++ map profile profiles;
          };
        }) systems
      );
    };
}
