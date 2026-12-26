{ pkgs }:
let
  # Cache dependencies across worktrees without disabling incremental workspace builds.
  rustcWrapper = pkgs.writeShellScript "commonplace-rustc" ''
    cargo_home="''${CARGO_HOME:-$HOME/.cargo}"
    case "''${CARGO_MANIFEST_DIR:-}" in
      "''${cargo_home%/}"/git/checkouts/* | "''${cargo_home%/}"/registry/src/*)
        export SCCACHE_IGNORE_SERVER_IO_ERROR=1
        exec ${pkgs.lib.getExe pkgs.sccache} "$@"
        ;;
    esac
    exec "$@"
  '';
in
{
  packages = with pkgs; [
    (import ./test-display.nix { inherit pkgs; })
    cargo-nextest
    gtk4
    libadwaita
    mold
    nodejs
    python3
    pkg-config
    poppler
    poppler-utils
    sccache
    sqlite
  ];
  env = {
    CARGO_BUILD_JOBS = "4";
    CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS = "-C link-arg=-fuse-ld=mold";
    RUSTC_WRAPPER = "${rustcWrapper}";
  };
  shellHook = ''
    export XDG_DATA_DIRS="${pkgs.gtk4}/share/gsettings-schemas/${pkgs.gtk4.name}''${XDG_DATA_DIRS:+:$XDG_DATA_DIRS}"
    ${pkgs.lib.getExe (import ./seed-target.nix { inherit pkgs; })}
  '';
}
