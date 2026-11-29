{ ... }:
{
  perSystem =
    { pkgs, ... }:
    let
      x2rss = pkgs.rustPlatform.buildRustPackage {
        pname = "x2rss";
        version = (fromTOML (builtins.readFile ../../Cargo.toml)).workspace.package.version;
        src = ../..;
        cargoLock.lockFile = ../../Cargo.lock;
        cargoBuildFlags = [
          "-p"
          "x2rss"
        ];
        cargoTestFlags = [
          "-p"
          "x2rss"
        ];

        meta = {
          description = "Convert X feeds to RSS";
          mainProgram = "x2rss";
          platforms = pkgs.lib.platforms.unix;
        };
      };
    in
    {
      packages = {
        default = x2rss;
        inherit x2rss;
      };
    };
}
