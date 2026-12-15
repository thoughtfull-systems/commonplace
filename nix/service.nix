{ self }:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.services.commonplace;
in
{
  options.services.commonplace = {
    enable = lib.mkEnableOption "Commonplace headless sync peer";
    port = lib.mkOption {
      type = lib.types.nullOr lib.types.port;
      default = null;
      example = 48084;
      description = ''
        Fixed IPv4 UDP port for incoming sync connections. Leave unset for
        automatic selection. Allow the chosen port on the trusted LAN separately.
      '';
    };
    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.commonplace-headless;
      defaultText = lib.literalExpression "commonplace.packages.${pkgs.stdenv.hostPlatform.system}.commonplace-headless";
      description = "Commonplace package used by the sync service.";
    };
  };

  config = lib.mkIf cfg.enable {
    users.groups.commonplace = { };
    users.users.commonplace = {
      isSystemUser = true;
      group = "commonplace";
      home = "/var/lib/commonplace";
    };
    systemd.services.commonplace = {
      description = "Commonplace sync peer";
      wantedBy = [ "multi-user.target" ];
      after = [ "network.target" ];
      environment = {
        COMMONPLACE_HOME = "/var/lib/commonplace";
      }
      // lib.optionalAttrs (cfg.port != null) { COMMONPLACE_PORT = toString cfg.port; };
      serviceConfig = {
        User = "commonplace";
        Group = "commonplace";
        StateDirectory = "commonplace";
        StateDirectoryMode = "0700";
        UMask = "0077";
        ExecStart = "${lib.getExe cfg.package} serve";
        Restart = "on-failure";
        RestartSec = "5s";
        NoNewPrivileges = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
      };
    };
  };
}
