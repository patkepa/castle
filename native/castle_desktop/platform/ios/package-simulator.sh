#!/usr/bin/env bash
set -euo pipefail

platform_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$platform_dir/../../../.." && pwd)"
target_dir="$repo/native/target"
case "${1:-tablet}" in
    mobile) device=iphone; family=1 ;;
    tablet) device=ipad; family=2 ;;
    *) echo "Usage: $0 [mobile|tablet]" >&2; exit 2 ;;
esac
app="$target_dir/castle-$device-simulator/Castle.app"

IPHONEOS_DEPLOYMENT_TARGET=26.0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_DEV_INCREMENTAL=false \
    cargo +stable build --locked --manifest-path "$repo/native/Cargo.toml" \
    --target-dir "$target_dir" --target aarch64-apple-ios-sim --package castle-desktop --bin castle-desktop

mkdir -p "$app"
cp "$target_dir/aarch64-apple-ios-sim/debug/castle-desktop" "$app/"
cp "$platform_dir/Info.plist" "$app/"
/usr/libexec/PlistBuddy -c "Set :UIDeviceFamily:0 $family" \
    -c "Set :CFBundleIdentifier app.castle.$device" \
    -c "Set :CFBundleURLTypes:0:CFBundleURLName app.castle.$device" "$app/Info.plist"
cp "$repo/examples/Library.castle" "$app/"
codesign --force --sign - "$app"
printf 'Built %s\n' "$app"
