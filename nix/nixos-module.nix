{ self, inputs, ... }:
{
  flake.nixosModules.default =
    {
      config,
      lib,
      pkgs,
      ...
    }:
    let
      cfg = config.services.x2rss;
      packages = self.packages.${pkgs.stdenv.hostPlatform.system};
      toml = pkgs.formats.toml { };
      settingsFile = toml.generate "x2rss.toml" (
        lib.recursiveUpdate cfg.settings (
          {
            public_url = cfg.publicUrl;
            llm = {
              server = "${cfg.llm.package}/bin/llama-server";
              model = toString cfg.llm.model;
              inherit (cfg.llm) threads;
            };
          }
          // lib.optionalAttrs (cfg.proxy != null) { inherit (cfg) proxy; }
        )
      );
      cmd = "${lib.getExe cfg.package} --state-dir /var/lib/x2rss --config ${settingsFile}";
      common = {
        User = "x2rss";
        DynamicUser = true;
        StateDirectory = "x2rss";
        StateDirectoryMode = "0750";
        NoNewPrivileges = true;
        PrivateTmp = true;
        ProtectHome = true;
        ProtectSystem = "strict";
        RestrictAddressFamilies = [
          "AF_INET"
          "AF_INET6"
          "AF_UNIX"
        ];
      };
      # Both persistent timers can catch up at boot. Queue the jobs rather than
      # using Conflicts=, which could stop an in-progress classification.
      job =
        script:
        common
        // {
          Type = "oneshot";
          MemoryHigh = "3G";
          Nice = 10;
          CPUWeight = 50;
          ExecStart = "${pkgs.util-linux}/bin/flock /var/lib/x2rss/batch.lock ${script}";
        };
      timer = schedule: {
        wantedBy = [ "timers.target" ];
        timerConfig = {
          OnCalendar = schedule;
          Persistent = true;
        };
      };
      port = lib.toInt (lib.last (lib.splitString ":" cfg.serve.listen));
    in
    {
      options.services.x2rss = with lib; {
        enable = mkEnableOption "x2rss daily news digests";
        package = mkOption {
          type = types.package;
          default = packages.x2rss;
        };
        publicUrl = mkOption {
          type = types.str;
          default = "http://localhost:${toString port}";
          description = "Base URL used in feed and OPML links.";
        };
        proxy = mkOption {
          type = types.nullOr types.str;
          default = null;
          description = "Optional non-secret source proxy URL.";
        };
        settings = mkOption {
          type = toml.type;
          default = { };
          description = "TOML overrides for the built-in configuration.";
        };
        llm = {
          package = mkOption {
            type = types.package;
            default = pkgs.llama-cpp;
          };
          model = mkOption {
            type = types.package;
            default = packages.qwen35-4b-gguf;
          };
          threads = mkOption {
            type = types.ints.positive;
            default = 2;
          };
        };
        fetchSchedule = mkOption {
          type = types.str;
          default = "*-*-* 00/3:00:00";
        };
        digestSchedule = mkOption {
          type = types.str;
          default = "*-*-* 06:00:00 Europe/Moscow";
        };
        serve = {
          enable = mkOption {
            type = types.bool;
            default = true;
          };
          listen = mkOption {
            type = types.strMatching ".+:[1-9][0-9]*";
            default = "0.0.0.0:7337";
          };
        };
        openFirewall = mkEnableOption "opening the feed server's TCP port";
      };
      config = lib.mkIf cfg.enable {
        assertions = [
          {
            assertion = !cfg.serve.enable || (port >= 1024 && port <= 65535);
            message = "x2rss requires an unprivileged listen port (1024–65535).";
          }
        ];
        networking.firewall.allowedTCPPorts = lib.optional (cfg.serve.enable && cfg.openFirewall) port;
        systemd.timers.x2rss-fetch = timer cfg.fetchSchedule;
        systemd.timers.x2rss-digest = timer cfg.digestSchedule;
        systemd.services.x2rss-fetch = {
          description = "Fetch and classify x2rss sources";
          after = [ "network-online.target" ];
          wants = [ "network-online.target" ];
          serviceConfig = job (
            pkgs.writeShellScript "x2rss-fetch-classify" ''
              # Exit 2 means source failures; classify the items that are available.
              ${cmd} fetch || { status=$?; [ "$status" = 2 ] || exit "$status"; }
              exec ${cmd} classify
            ''
          );
        };
        systemd.services.x2rss-digest = {
          description = "Publish x2rss digests";
          serviceConfig = job (pkgs.writeShellScript "x2rss-digest" "exec ${cmd} digest");
        };
        systemd.services.x2rss-serve = lib.mkIf cfg.serve.enable {
          description = "Serve x2rss feeds";
          wantedBy = [ "multi-user.target" ];
          serviceConfig = common // {
            StateDirectory = "x2rss::ro";
            ExecStart = "${cmd} serve --listen ${cfg.serve.listen}";
            Restart = "on-failure";
          };
        };
      };
    };

  perSystem =
    { pkgs, ... }:
    let
      system = "x86_64-linux";
      evaluated =
        (inputs.nixpkgs.lib.nixosSystem {
          inherit system;
          modules = [
            self.nixosModules.default
            {
              services.x2rss = {
                enable = true;
                openFirewall = true;
              };
              system.stateVersion = "26.11";
            }
          ];
        }).config;
      units = evaluated.systemd.units;
      names = [
        "x2rss-fetch.service"
        "x2rss-fetch.timer"
        "x2rss-digest.service"
        "x2rss-digest.timer"
        "x2rss-serve.service"
      ];
    in
    {
      checks.nixos-module =
        assert evaluated.services.x2rss.package == self.packages.${system}.x2rss;
        assert evaluated.services.x2rss.llm.model == self.packages.${system}.qwen35-4b-gguf;
        assert builtins.elem 7337 evaluated.networking.firewall.allowedTCPPorts;
        assert builtins.all (name: builtins.stringLength units.${name}.text > 0) names;
        pkgs.runCommand "x2rss-nixos-module-evaluation" { } "touch $out";
    };
}
