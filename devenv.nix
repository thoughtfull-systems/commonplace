{ pkgs, ... }:

let
  dev = import ./nix/dev.nix { inherit pkgs; };
  sdk = (pkgs.androidenv.override { licenseAccepted = true; }).composeAndroidPackages {
    buildToolsVersions = [ "36.0.0" ];
    cmakeVersions = [ ];
    includeNDK = true;
    ndkVersions = [ "28.2.13676358" ];
    platformVersions = [ "36" ];
    toolsVersion = null;
  };
  androidHome = "${sdk.androidsdk}/libexec/android-sdk";
in
{
  cachix.enable = false;
  languages.rust.enable = true;
  inherit (dev) env packages;
  enterShell = dev.shellHook;

  profiles.android.module = {
    scripts.commonplace-android-install.exec = ''
      exec sh "$DEVENV_ROOT/android/install-release.sh" "$@"
    '';

    env = {
      ANDROID_HOME = androidHome;
      ANDROID_NDK_HOME = "${androidHome}/ndk/28.2.13676358";
      GRADLE_OPTS = "-Dorg.gradle.project.android.aapt2FromMavenOverride=${androidHome}/build-tools/36.0.0/aapt2";
      JAVA_HOME = "${pkgs.jdk17}";
    };
    languages.rust = {
      channel = "stable";
      targets = [
        "aarch64-linux-android"
        "x86_64-linux-android"
      ];
    };
    packages = [
      sdk.androidsdk
      pkgs.cargo-ndk
      pkgs.gradle
      pkgs.jdk17
      pkgs.librsvg
    ];
  };
}
