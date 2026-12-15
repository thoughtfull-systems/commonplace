#!/bin/sh
set -eu
out=$1
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target/android}"

cargo build --locked -p commonplace-core --features bindgen
mkdir -p "$out/host"
cp "$CARGO_TARGET_DIR/debug/libcommonplace_core.so" "$out/host/"
cargo run --locked -p commonplace-core --features bindgen --bin commonplace-bindgen -- generate \
    --library "$CARGO_TARGET_DIR/debug/libcommonplace_core.so" --language kotlin \
    --metadata-no-deps --config "$PWD/android/uniffi.toml" --out-dir "$out/kotlin" --no-format
cargo ndk -t arm64-v8a -t x86_64 --platform 26 \
    build --locked -p commonplace-core --lib --features mobile --release

# cargo-ndk's output directory would also include the unused iroh cdylibs.
mkdir -p "$out/jniLibs/arm64-v8a" "$out/jniLibs/x86_64"
cp "$CARGO_TARGET_DIR/aarch64-linux-android/release/libcommonplace_core.so" "$out/jniLibs/arm64-v8a/"
cp "$CARGO_TARGET_DIR/x86_64-linux-android/release/libcommonplace_core.so" "$out/jniLibs/x86_64/"
