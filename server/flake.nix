{
  description = "What a drydock server is built from";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    home-manager = {
      url = "github:nix-community/home-manager/master";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  # Pure: nothing here reads the environment, so one tree gives one build.
  outputs =
    { nixpkgs, home-manager, ... }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      # drydock-core's PLATFORM_USER and DRYDOCK_HOME: keep the two in step.
      username = "drydock";
      homeDirectory = "/home/drydock";

      # Built from legacyPackages, so it evaluates without an unfree config. drydock-server has
      # its own lock file; drydock-core is the library under it.
      serverPackage =
        s:
        nixpkgs.legacyPackages.${s}.rustPlatform.buildRustPackage {
          pname = "drydock-server";
          version = "0.11.0";
          doCheck = false;
          src = nixpkgs.lib.fileset.toSource {
            root = ./.;
            fileset = nixpkgs.lib.fileset.unions [
              ./drydock-core
              ./drydock-server
            ];
          };
          sourceRoot = "source/drydock-server";
          cargoLock.lockFile = ./drydock-server/Cargo.lock;
        };

      # What every app user runs (drydock-app: the shared profile) and the registry files
      # beside it (drydock-containers), both from home/containers.nix.
      appTools =
        s:
        let
          p = nixpkgs.legacyPackages.${s};
          containers = import ./home/containers.nix p;
        in
        {
          drydock-app = p.buildEnv {
            name = "drydock-app";
            paths = containers.packages;
          };
          drydock-containers = p.linkFarm "drydock-containers" {
            "registries.conf" = p.writeText "registries.conf" containers.registries;
            "policy.json" = p.writeText "policy.json" containers.policy;
          };
        };
    in
    {
      packages = nixpkgs.lib.genAttrs systems (
        s:
        {
          drydock-server = serverPackage s;
          home-manager = home-manager.packages.${s}.default;
        }
        // appTools s
      );

      homeConfigurations = builtins.listToAttrs (
        map (s: {
          name = "${username}@${s}";
          value = home-manager.lib.homeManagerConfiguration {
            pkgs = import nixpkgs {
              system = s;
              config.allowUnfreePredicate = pkg: builtins.elem (nixpkgs.lib.getName pkg) [ "1password-cli" ];
            };
            modules = [
              {
                home.username = username;
                home.homeDirectory = homeDirectory;
              }
              ./home/server.nix
            ];
          };
        }) systems
      );
    };
}
