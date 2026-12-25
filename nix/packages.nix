{ pkgs, craneLib }:
let
  inherit (pkgs) lib;
  root = ../.;
  src = lib.fileset.toSource {
    inherit root;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../core
      ../linux
    ];
  };

  # Cache one dependency build per feature set. Both desktop channels and tests
  # reuse the same artifacts. The server can be built without a graphics stack.
  settings = desktop: {
    inherit src;
    inherit ((lib.importTOML ../Cargo.toml).workspace.package) version;
    pname = if desktop then "commonplace" else "commonplace-headless";
    strictDeps = true;
    cargoExtraArgs = "--locked --workspace" + lib.optionalString (!desktop) " --no-default-features";
    env.RUSTFLAGS = "-C link-arg=-fuse-ld=mold";
    buildInputs = lib.optionals desktop [
      pkgs.gtk4
      pkgs.libadwaita
      pkgs.poppler
    ];
    nativeBuildInputs = [
      pkgs.mold
      pkgs.pkg-config
    ]
    ++ lib.optionals desktop [ pkgs.wrapGAppsHook4 ];
  };
  cached =
    desktop:
    let
      args = settings desktop;
    in
    args // { cargoArtifacts = craneLib.buildDepsOnly args; };
  gui = cached true;
  server = cached false;

  application =
    { desktop, production }:
    let
      args = if desktop then gui else server;
      suffix = lib.optionalString (!production) "-dev";
      command = "commonplace${suffix}";
      appId = "systems.thoughtfull.CommonplaceNext" + lib.optionalString (!production) ".Dev";
      launcher = pkgs.makeDesktopItem {
        name = appId;
        desktopName = if production then "Commonplace" else "Commonplace (Development)";
        icon = appId;
        exec = "${command} %u";
        mimeTypes = lib.optional production "x-scheme-handler/commonplace";
        startupWMClass = appId;
        categories = [
          "Office"
          "Utility"
        ];
        actions.Capture = {
          name = "Quick Capture";
          exec = "${command} capture";
        };
      };
    in
    craneLib.buildPackage (
      args
      // {
        pname = args.pname + suffix;
        cargoExtraArgs =
          "--locked -p commonplace"
          + lib.optionalString (!desktop) " --no-default-features"
          + lib.optionalString production " --features production";
        doCheck = false;
        preFixup = lib.optionalString desktop ''
          gappsWrapperArgs+=(--prefix PATH : ${lib.makeBinPath [ pkgs.poppler-utils ]})
        '';
        postInstall =
          lib.optionalString (!production) ''
            mv "$out/bin/commonplace" "$out/bin/${command}"
          ''
          + lib.optionalString desktop ''
            install -Dm644 ${launcher}/share/applications/${appId}.desktop \
              "$out/share/applications/${appId}.desktop"
            install -Dm644 linux/data/commonplace.svg \
              "$out/share/icons/hicolor/scalable/apps/${appId}.svg"
          '';
        meta = {
          mainProgram = command;
          platforms = lib.platforms.linux;
        };
      }
    );
in
{
  packages = {
    commonplace = application {
      desktop = true;
      production = true;
    };
    commonplace-dev = application {
      desktop = true;
      production = false;
    };
    commonplace-headless = application {
      desktop = false;
      production = true;
    };
  };
  checks.tests = craneLib.cargoTest (
    gui
    // {
      nativeBuildInputs = gui.nativeBuildInputs ++ [ pkgs.poppler-utils ];
      preCheck = ''
        export HOME="$TMPDIR"
        export COMMONPLACE_HOME="$TMPDIR/test-library"
      '';
      postCheck = ''
        ${lib.getExe (import ./test-display.nix { inherit pkgs; })} \
          cargo test --locked --release -p commonplace desktop::tests::capture_edit_process -- --ignored
      '';
    }
  );
}
