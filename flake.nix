{
  description = "Commonplace, a private local-first notebook for Linux and Android";

  inputs = {
    crane.url = "github:ipetkov/crane";
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  outputs =
    {
      self,
      crane,
      nixpkgs,
    }:
    let
      eachSystem = nixpkgs.lib.genAttrs [
        "x86_64-linux"
        "aarch64-linux"
      ];
      build =
        pkgs:
        import ./nix/packages.nix {
          inherit pkgs;
          craneLib = crane.mkLib pkgs;
        };
      builds = eachSystem (system: build nixpkgs.legacyPackages.${system});
    in
    {
      packages = eachSystem (
        system:
        builds.${system}.packages
        // {
          default = self.packages.${system}.commonplace;
        }
      );
      overlays.default = final: _: (build final).packages;
      checks = eachSystem (system: builds.${system}.checks);
      nixosModules.default = import ./nix/service.nix { inherit self; };

      devShells = eachSystem (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          dev = import ./nix/dev.nix { inherit pkgs; };
        in
        {
          default = pkgs.mkShell {
            inherit (dev) env shellHook;
            packages =
              dev.packages
              ++ (with pkgs; [
                cargo
                rustc
                rustfmt
                clippy
              ]);
          };
        }
      );
    };
}
