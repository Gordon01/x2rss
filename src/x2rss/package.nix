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
        nativeBuildInputs = [ pkgs.pkg-config ];
        buildInputs = [
          pkgs.aws-lc
          pkgs.sqlite
        ];
        cargoBuildFlags = [
          "-p"
          "x2rss"
        ];
        cargoTestFlags = [ "--workspace" ];

        meta = {
          description = "Daily per-topic RSS digests of tech news";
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
      checks = { inherit x2rss; };
    };
}
