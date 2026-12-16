#!/bin/sh
set -eu

usage() {
    printf '%s\n' 'Usage: commonplace-android-install [--build-only]'
    printf '%s\n' 'Build, sign and verify the production APK, then install it with adb.'
    printf '%s\n' 'Set COMMONPLACE_ANDROID_KEYSTORE and COMMONPLACE_ANDROID_KEY_ALIAS to use an existing release key.'
}

if [ "$#" -gt 1 ]; then
    usage >&2
    exit 2
fi
case "${1:-}" in
    '') build_only=false ;;
    --build-only) build_only=true ;;
    -h|--help) usage; exit 0 ;;
    *) usage >&2; exit 2 ;;
esac

project_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd -P)
keystore=${COMMONPLACE_ANDROID_KEYSTORE:-"$HOME/.local/share/commonplace-next/signing/release.p12"}
if [ ! -f "$keystore" ] || [ ! -r "$keystore" ]; then
    printf 'Release keystore is missing or unreadable: %s\n' "$keystore" >&2
    printf '%s\n' 'See the Production install section of docs/android.md for setup.' >&2
    exit 1
fi
keystore=$(realpath -e -- "$keystore")
case "$keystore" in
    "$project_root"/*)
        printf '%s\n' 'Keep the release keystore outside the repository.' >&2
        exit 1
        ;;
esac

sdk=${ANDROID_HOME:?Enter the Android devenv profile first}
build_tools="$sdk/build-tools/36.0.0"
apk_dir="$project_root/android/app/build/outputs/apk/release"
signed_apk="$apk_dir/commonplace.apk"

"$project_root/android/build.sh" assembleRelease

# Publish the APK only after both verification steps succeed.
staged_apk=$(mktemp --suffix=.apk "$apk_dir/.commonplace.XXXXXXXX")
trap 'rm -f -- "$staged_apk"' EXIT
"$build_tools/apksigner" sign \
    --ks "$keystore" \
    --ks-key-alias "${COMMONPLACE_ANDROID_KEY_ALIAS:-commonplace}" \
    --v4-signing-enabled false \
    --out "$staged_apk" \
    "$apk_dir/app-release-unsigned.apk"
"$build_tools/apksigner" verify --verbose --print-certs "$staged_apk"
"$build_tools/zipalign" -c -P 16 4 "$staged_apk"
mv -fT -- "$staged_apk" "$signed_apk"
printf 'Verified APK: %s\n' "$signed_apk"

if [ "$build_only" = false ]; then
    "$sdk/platform-tools/adb" install -r "$signed_apk"
fi
