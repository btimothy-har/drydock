# On a Mac, an sshd of the person's own on one private address, key login only. A server has
# Tailscale from its first boot, so there the profile adds nothing.
{
  config,
  lib,
  pkgs,
  values,
  isDarwin,
  ...
}:
let
  p = values.private;
  address = if p == null then "" else p.address;
  port = p.port or 2222;
  forwards = p.forwards or [ ];
  # Any port on the Mac itself is open to a login, as apps such as Moshi reach their daemon on
  # the Mac through the login; `forwards` adds places beyond the Mac.
  permitOpen = [
    "localhost:*"
    "127.0.0.1:*"
    "[::1]:*"
  ]
  ++ forwards;
  home = config.home.homeDirectory;
  dir = "${home}/.local/state/drydock/sshd";
  hostKey = "${dir}/ssh_host_ed25519_key";
  log = "${dir}/sshd.log";
  isIp =
    builtins.match "([0-9]{1,3}[.]){3}[0-9]{1,3}" address != null
    || builtins.match "[0-9A-Fa-f:]*:[0-9A-Fa-f:]*" address != null;
  # Every spelling of the unspecified address (0.0.0.0, ::, ::0) listens everywhere.
  isWildcard = builtins.match "[0:.]+" address != null;
  # A literal host and a port or *: "any" has no colon, and a * host is no address.
  isForward = d: builtins.match "[^[:space:]*]+:([0-9]+|[*])" d != null;

  # The agent runs the store copy of ~/.config/drydock/sshd_config, so a changed config changes the
  # agent's plist and Home Manager restarts it.
  sshdConfig = config.xdg.configFile."drydock/sshd_config".source;
  sshdText = ''
    Port ${toString port}
    ListenAddress ${address}
    HostKey ${hostKey}
    PidFile ${dir}/sshd.pid
    AuthorizedKeysFile ${home}/.ssh/authorized_keys
    AllowUsers ${config.home.username}
    PubkeyAuthentication yes
    PasswordAuthentication no
    KbdInteractiveAuthentication no
    AuthenticationMethods publickey
    UsePAM no
    PermitRootLogin no
    PermitEmptyPasswords no
    PermitUserEnvironment no
    PermitTunnel no
    X11Forwarding no
    AllowAgentForwarding no
    AllowTcpForwarding local
    PermitOpen ${lib.concatStringsSep " " permitOpen}
    AllowStreamLocalForwarding no
    StrictModes yes
    LogLevel VERBOSE
    SetEnv PATH=${config.home.profileDirectory}/bin:${home}/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin
  '';
in
if !isDarwin then
  { }
else if !isIp || isWildcard then
  throw "private.address must be one specific IP address, not ${builtins.toJSON address}"
else if !builtins.all isForward forwards then
  throw "private.forwards entries must be host:port or host:*, not ${builtins.toJSON forwards}"
else if !(builtins.isInt port && port > 0 && port < 65536) then
  throw "private.port must be a whole number from 1 to 65535, not ${builtins.toJSON port}"
else
  {
    xdg.configFile."drydock/sshd_config".text = sshdText;

    # The host key is secret, so it is made here and never put in the store. The config is
    # checked before the agents are set up, so a bad one stops the switch before a restart.
    home.activation.drydockSshd =
      lib.hm.dag.entryBetween [ "linkGeneration" "setupLaunchAgents" ] [ "writeBoundary" ]
        ''
          run mkdir -p "${dir}"
          run chmod 700 "${dir}"
          if [ ! -e "${hostKey}" ]; then
            run /usr/bin/ssh-keygen -q -t ed25519 -N "" -f "${hostKey}"
          fi
          if [ ! -e "${log}" ]; then
            (umask 077 && run touch "${log}")
          fi
          run /usr/sbin/sshd -t -f ${sshdConfig}
        '';

    launchd.agents.drydock-sshd = {
      enable = true;
      config = {
        ProgramArguments = [
          "/usr/sbin/sshd"
          "-D"
          "-e"
          "-f"
          "${sshdConfig}"
        ];
        RunAtLoad = true;
        KeepAlive = true;
        ThrottleInterval = 10;
        StandardErrorPath = log;
      };
    };

    # Keeps a day or two of log: each day sshd.log becomes sshd.log.1 and is emptied in place,
    # which sshd, writing through launchd's appending descriptor, keeps writing to. A calendar
    # time runs on wake after a missed night.
    launchd.agents.drydock-sshd-log-trim = {
      enable = true;
      config = {
        ProgramArguments = [
          "/bin/sh"
          "-c"
          "umask 077; cp -f ${log} ${log}.1 && : > ${log}"
        ];
        StartCalendarInterval = {
          Hour = 4;
          Minute = 0;
        };
      };
    };
  }
