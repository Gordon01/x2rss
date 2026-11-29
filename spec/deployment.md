# Deployment

Target: `cloud` in `~/Documents/development/nix/ftdpkgs`.

1. Add the flake input in `ftdpkgs/flake.nix`:

   ```nix
   x2rss = {
     url = "github:Gordon01/x2rss";
     inputs.nixpkgs.follows = "nixpkgs";
   };
   ```

2. In `nixos/cloud.nix`, import `inputs.x2rss.nixosModules.default` and enable it:

   ```nix
   services.x2rss = {
     enable = true;
     openFirewall = true;
   };
   ```

3. Deploy, then verify with `systemctl start x2rss-fetch` and `x2rss sources`.

4. Subscribe to `http://<cloud-ip>/index.opml` or `http://<cloud-ip>/<topic>.xml`.

## Optional HTTPS

Set `nginx.hostName` to a name that resolves to the host, e.g. `<a-b-c-d>.sslip.io` (no signup) or a free `*.dedyn.io` from deSEC, and set `security.acme.acceptTerms` and `security.acme.defaults.email`.

## Optional proxy

If a source becomes unreachable from the host, set `services.x2rss.proxy` (or `proxy` on that source) to the proxy URL, e.g. `socks5h://<host>:<port>`.
