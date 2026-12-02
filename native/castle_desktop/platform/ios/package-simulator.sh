#!/usr/bin/env bash
set -euo pipefail

platform_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$platform_dir/../../../.." && pwd)"
target_dir="$repo/native/target"
app="$target_dir/castle-ipad-simulator/Castle.app"

IPHONEOS_DEPLOYMENT_TARGET=26.0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_DEV_INCREMENTAL=false \
    cargo +stable build --locked --manifest-path "$repo/native/Cargo.toml" \
    --target-dir "$target_dir" --target aarch64-apple-ios-sim --package castle-desktop --bin castle-desktop

mkdir -p "$app/library"
cp "$target_dir/aarch64-apple-ios-sim/debug/castle-desktop" "$app/"
cp "$platform_dir/Info.plist" "$app/"
rsync -a --delete --exclude=.castle --exclude=.DS_Store "$repo/examples/library/" "$app/library/"
codesign --force --sign - "$app"
printf 'Built %s\n' "$app"
