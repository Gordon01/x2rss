{ self, inputs, ... }:
# Unfinished and ignored by import-tree (leading underscore); see TASKS.md.
{
  perSystem =
    { system, pkgs, ... }:
    {
      checks = pkgs.lib.optionalAttrs (system == "x86_64-linux") {
        x2rss-vm = inputs.nixpkgs.legacyPackages.${system}.testers.nixosTest {
          name = "x2rss-vm";
          nodes.machine =
            {
              config,
              pkgs,
              ...
            }:
            {
              imports = [ self.nixosModules.default ];
              boot.loader.grub.enable = false;
              system.stateVersion = "26.11";
              networking.firewall.allowedTCPPorts = [
                7337
                18080
              ];

              environment.systemPackages = [
                pkgs.python3
                pkgs.curl
              ];

              systemd.services.x2rss-fixture = {
                description = "x2rss VM fixture HTTP server";
                wantedBy = [ "multi-user.target" ];
                serviceConfig = {
                  ExecStart = "${pkgs.python3}/bin/python3 -m http.server 18080 --directory /var/lib/x2rss-fixtures";
                  DynamicUser = true;
                  StateDirectory = "x2rss-fixtures";
                };
              };

              systemd.services.x2rss-fetch.serviceConfig.ExecStartPost = pkgs.lib.mkForce "";

              services.x2rss = {
                enable = true;
                publicUrl = "http://127.0.0.1:7337";
                openFirewall = true;
                settings = {
                  sources = [
                    {
                      name = "fixture";
                      kind = "rss";
                      url = "http://127.0.0.1:18080/feed.xml";
                      topic = "linux";
                    }
                  ];
                  topics = {
                    linux.description = "Linux kernel and distributions.";
                    linux.title = "Linux";
                  };
                };
              };

              systemd.services.x2rss-fixture.preStart = ''
                mkdir -p /var/lib/x2rss-fixtures
                cat > /var/lib/x2rss-fixtures/feed.xml <<'EOF'
                <?xml version="1.0"?><rss version="2.0"><channel><title>Fixture</title><link>http://127.0.0.1/</link><description>test</description><item><title>NixOS 26.11 released</title><link>https://nixos.org/release</link><guid>fixture-1</guid><description>Linux distributions and the Nix ecosystem.</description></item></channel></rss>
                EOF
              '';
            };

          testScript = ''
            machine.start()
            machine.wait_for_unit("x2rss-fixture.service")
            machine.wait_for_unit("x2rss-serve.service")
            machine.succeed("curl --fail http://127.0.0.1:7337/healthz")
            machine.succeed("systemctl start x2rss-fetch.service")
            machine.succeed("systemctl is-active x2rss-fetch.service")
            machine.succeed("systemctl start x2rss-digest.service")
            machine.succeed("curl --fail http://127.0.0.1:7337/linux.xml | grep 'NixOS 26.11 released'")
            machine.succeed("curl --fail http://127.0.0.1:7337/index.opml | grep 'Linux'")
            machine.succeed("curl --fail http://127.0.0.1:7337/")
          '';
        };
      };
    };
}
