{ pkgs }:
pkgs.writeShellApplication {
  name = "commonplace-seed-target";
  runtimeInputs = with pkgs; [
    coreutils
    findutils
    git
    util-linux
  ];
  text = ''
    # Run only in new linked worktrees. Keep primary checkouts and custom targets untouched.
    [[ -f .git && -f Cargo.toml && ! -e target && -z ''${CARGO_TARGET_DIR:-} ]] || exit 0
    common=$(git rev-parse --path-format=absolute --git-common-dir)
    from="$(dirname "$common")/target/debug"
    [[ -d $from/deps && -f $from/.cargo-build-lock ]] || exit 0
    staging=$(mktemp -d ./.commonplace-cache.XXXXXX)
    trap 'rm -rf "$staging"' EXIT
    mkdir "$staging/debug"

    # Keep the operation cheap. A busy Cargo process or a filesystem without
    # reflinks leaves this checkout ready for a normal cold build.
    if ! flock --shared --nonblock "$from/.cargo-build-lock" \
      find "$from" -maxdepth 1 -mindepth 1 ! -name incremental ! -name '.cargo-*' \
        -exec cp -a --reflink=always -t "$staging/debug" {} +; then
      exit 0
    fi
    # Workspace crate fingerprints refer to another checkout's sources.
    find "$staging/debug/.fingerprint" -mindepth 1 -maxdepth 1 -name 'commonplace-*' \
      -exec rm -rf {} +
    mv -Tn "$staging" target
  '';
}
