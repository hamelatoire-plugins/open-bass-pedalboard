#!/usr/bin/env bash
# Builds target/bundled/<name> AUv3.app, the host app that carries the AUv3 extension
# (ADR 0073), from the universal CLAP. Run `cargo xtask bundle-universal bass-pedalboard --release`
# first. macOS only, and it needs Xcode itself, not just the Command Line Tools: clap-wrapper
# links the appex with the Xcode generator.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)

name=$(sed -nE 's/^name = "(.*)"/\1/p' "$root/bundler.toml" | head -n 1)
version=$(sed -nE '/^\[package\]/,/^\[/ s/^version = "(.*)"/\1/p' "$root/Cargo.toml" | head -n 1)
clap="$root/target/bundled/$name.clap"
if [[ ! -d "$clap" ]]; then
  echo "$clap is missing. Run: cargo xtask bundle-universal bass-pedalboard --release" >&2
  exit 1
fi
if ! xcodebuild -version >/dev/null 2>&1; then
  echo "The AUv3 needs Xcode. Install it, then: sudo xcode-select -s /Applications/Xcode.app" >&2
  exit 1
fi

build="$root/target/auv3"
cmake -S "$root/au" -B "$build" -G Xcode \
  -DCMAKE_OSX_ARCHITECTURES="arm64;x86_64" \
  -DCMAKE_OSX_DEPLOYMENT_TARGET="${AUV3_DEPLOYMENT_TARGET:-11.0}" \
  -DPLUGIN_CLAP="$clap" -DPLUGIN_NAME="$name" -DPLUGIN_VERSION="$version"
cmake --build "$build" --config Release --target bass_pedalboard_auv3_app -- -quiet

app=$(find "$build" -name "$name AUv3.app" -type d -prune | head -n 1)
[[ -n $app ]] || { echo "The build made no $name AUv3.app" >&2; exit 1; }
[[ -d "$app/Contents/PlugIns/$name.appex" ]] || { echo "$app holds no $name.appex" >&2; exit 1; }
rm -rf "$root/target/bundled/$name AUv3.app"
# ditto keeps the appex's signature and its entitlements as the build left them.
ditto "$app" "$root/target/bundled/$name AUv3.app"
# Sign the app around the appex without re-signing the appex, which would drop its sandbox
# entitlement and stop macOS registering it.
codesign --force --sign - "$root/target/bundled/$name AUv3.app"
echo "Built target/bundled/$name AUv3.app ($version)"
