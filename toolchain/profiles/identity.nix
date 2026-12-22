# Who commits: the name and email everywhere, and on a Mac signing with the SSH key that
# 1Password holds. There is no key file; servers do not sign.
{
  config,
  lib,
  values,
  isDarwin,
  ...
}:
let
  id = values.identity;
  signs = isDarwin && id.signing_key or null != null;
  allowedSigners = "${config.xdg.configHome}/git/allowed_signers";
in
if id == null || id.name or "" == "" || id.email or "" == "" then
  throw "the profile identity needs a name and an email"
else
  {
    programs.git.settings = {
      user = {
        inherit (id) name email;
      }
      // lib.optionalAttrs signs { signingkey = id.signing_key; };
    }
    // lib.optionalAttrs signs {
      gpg.format = "ssh";
      gpg.ssh.program = "/Applications/1Password.app/Contents/MacOS/op-ssh-sign";
      gpg.ssh.allowedSignersFile = allowedSigners;
      commit.gpgsign = true;
    };
    xdg.configFile."git/allowed_signers" = lib.mkIf signs {
      text = ''
        ${id.email} namespaces="git" ${id.signing_key}
      '';
    };
  }
