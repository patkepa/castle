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

bundle_id="${CASTLE_SIMULATOR_BUNDLE_ID:-app.castle.$device}"
mkdir -p "$app"
# Simulator Keychain checks the application's access group even for ad-hoc builds.
entitlements="$target_dir/castle-$device-simulator/keychain.plist"
cat > "$entitlements" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>application-identifier</key><string>CASTLEDEMO.$bundle_id</string>
<key>keychain-access-groups</key><array><string>CASTLEDEMO.$bundle_id</string></array>
</dict></plist>
PLIST
/usr/bin/derq query -f xml -i "$entitlements" -o "$entitlements.der" --raw

IPHONEOS_DEPLOYMENT_TARGET=26.0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_DEV_INCREMENTAL=false \
    cargo +stable rustc --locked --manifest-path "$repo/native/Cargo.toml" \
    --target-dir "$target_dir" --target aarch64-apple-ios-sim --package castle-desktop --bin castle-desktop -- \
    -C "link-arg=-Wl,-sectcreate,__TEXT,__entitlements,$entitlements" \
    -C "link-arg=-Wl,-sectcreate,__TEXT,__ents_der,$entitlements.der"

mkdir -p "$app"
cp "$target_dir/aarch64-apple-ios-sim/debug/castle-desktop" "$app/"
cp "$platform_dir/Info.plist" "$app/"
/usr/libexec/PlistBuddy -c "Set :UIDeviceFamily:0 $family" \
    -c "Set :CFBundleIdentifier $bundle_id" \
    -c "Set :CFBundleURLTypes:0:CFBundleURLName $bundle_id" "$app/Info.plist"
cp "$repo/examples/Library.castle" "$app/"
codesign --force --sign - "$app"
printf 'Built %s\n' "$app"
