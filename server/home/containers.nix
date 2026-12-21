# The container tools and their registry settings, in one place: the flake's drydock-app and
# drydock-containers, which the app users take.
pkgs: {
  packages = [
    pkgs.podman
    pkgs.podman-compose
  ];

  # Prefer ghcr.io for unqualified pulls
  registries = ''
    unqualified-search-registries = ["ghcr.io", "docker.io"]
  '';

  # Allow all registries
  policy = builtins.toJSON {
    default = [ { type = "insecureAcceptAnything"; } ];
  };
}
