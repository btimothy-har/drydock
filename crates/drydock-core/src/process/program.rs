/// The programs drydock starts. On the Mac each can be replaced through its `DRYDOCK_*` variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    Op,
    Ssh,
    Nix,
    Curl,
    Cloudflared,
    Tailscale,
    Runuser,
    Systemctl,
    Useradd,
    Usermod,
    Userdel,
    Loginctl,
    SystemdTmpfiles,
    ApparmorParser,
    Id,
    Tofu,
    SshKeygen,
    SshAgent,
    SshAdd,
    Sh,
}

impl Program {
    pub fn name(self) -> &'static str {
        match self {
            Program::Op => "op",
            Program::Ssh => "ssh",
            Program::Nix => "nix",
            Program::Curl => "curl",
            Program::Cloudflared => "cloudflared",
            Program::Tailscale => "tailscale",
            Program::Runuser => "runuser",
            Program::Systemctl => "systemctl",
            Program::Useradd => "useradd",
            Program::Usermod => "usermod",
            Program::Userdel => "userdel",
            Program::Loginctl => "loginctl",
            Program::SystemdTmpfiles => "systemd-tmpfiles",
            Program::ApparmorParser => "apparmor_parser",
            Program::Id => "id",
            Program::Tofu => "tofu",
            Program::SshKeygen => "ssh-keygen",
            Program::SshAgent => "ssh-agent",
            Program::SshAdd => "ssh-add",
            Program::Sh => "sh",
        }
    }

    pub fn env_var(self) -> &'static str {
        match self {
            Program::Op => "DRYDOCK_OP",
            Program::Ssh => "DRYDOCK_SSH",
            Program::Nix => "DRYDOCK_NIX",
            Program::Curl => "DRYDOCK_CURL",
            Program::Cloudflared => "DRYDOCK_CLOUDFLARED",
            Program::Tailscale => "DRYDOCK_TAILSCALE",
            Program::Runuser => "DRYDOCK_RUNUSER",
            Program::Systemctl => "DRYDOCK_SYSTEMCTL",
            Program::Useradd => "DRYDOCK_USERADD",
            Program::Usermod => "DRYDOCK_USERMOD",
            Program::Userdel => "DRYDOCK_USERDEL",
            Program::Loginctl => "DRYDOCK_LOGINCTL",
            Program::SystemdTmpfiles => "DRYDOCK_SYSTEMD_TMPFILES",
            Program::ApparmorParser => "DRYDOCK_APPARMOR_PARSER",
            Program::Id => "DRYDOCK_ID",
            Program::Tofu => "DRYDOCK_TOFU",
            Program::SshKeygen => "DRYDOCK_SSH_KEYGEN",
            Program::SshAgent => "DRYDOCK_SSH_AGENT",
            Program::SshAdd => "DRYDOCK_SSH_ADD",
            Program::Sh => "DRYDOCK_SH",
        }
    }
}
