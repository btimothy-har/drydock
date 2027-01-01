# The names of the packages each profile of a toolchain tree brings, for every system the tree
# has: dev/check-profile-docs.sh compares them with the profiles' pages. `tree` is the toolchain
# tree and `bare` a copy of it whose base.nix sets nothing, so that base is measured like the
# others and what Home Manager always holds is left out. Evaluates only; builds nothing.
{ tree, bare }:
let
  whole = builtins.getFlake "path:${tree}";
  empty = builtins.getFlake "path:${bare}";
  names = c: map (p: p.pname or (builtins.parseDrvName p.name).name) c.config.home.packages;
  profiles = map (f: builtins.substring 0 (builtins.stringLength f - 4) f) (
    builtins.filter (f: builtins.match ".*\\.nix" f != null) (
      builtins.attrNames (builtins.readDir "${tree}/profiles")
    )
  );
in
builtins.mapAttrs (
  system: none:
  builtins.listToAttrs (
    map (profile: {
      name = profile;
      value = builtins.filter (n: !builtins.elem n (names none)) (
        names (none.extendModules { modules = [ "${whole.outPath}/profiles/${profile}.nix" ]; })
      );
    }) profiles
  )
) empty.homeConfigurations
