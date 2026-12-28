#!/usr/bin/env bash
# Builds the Rust side of the iOS app: an XCFramework for iPhones and the
# simulator, and the Swift file that calls it. Needs a Mac with Xcode.
#
#   scripts/ios-rust.sh [output folder, default ios/KuragariKit]
#
# "--swift-only" writes just the Swift file and headers, on any system.
set -euo pipefail
cd "$(dirname "$0")/.."

swift_only=false
if [ "${1:-}" = "--swift-only" ]; then
    swift_only=true
    shift
fi
out="${1:-ios/KuragariKit}"
target_dir="$(cargo metadata --format-version 1 --no-deps | sed 's/.*"target_directory":"\([^"]*\)".*/\1/')"

# The Swift side is read from the finished library, whichever system it's for.
bindgen() { # bindgen <library>
    rm -rf "$out/Sources" "$out/Headers"
    mkdir -p "$out/Sources/KuragariKit" "$out/Headers"
    local tool=(cargo run --quiet --locked -p kuragari-ffi --features bindgen --bin uniffi-bindgen-swift --)
    "${tool[@]}" --swift-sources "$1" "$out/Sources/KuragariKit"
    "${tool[@]}" --headers "$1" "$out/Headers"
    "${tool[@]}" --modulemap --module-name kuragari_ffiFFI --modulemap-filename module.modulemap "$1" "$out/Headers"
}

if $swift_only; then
    cargo rustc --locked -p kuragari-ffi --lib --crate-type staticlib
    bindgen "$target_dir/debug/libkuragari_ffi.a"
    exit
fi

# The oldest iOS the app runs on.
export IPHONEOS_DEPLOYMENT_TARGET=18.0
for target in aarch64-apple-ios aarch64-apple-ios-sim; do
    rustup target add "$target"
    cargo rustc --locked --release -p kuragari-ffi --lib --crate-type staticlib --target "$target"
done
bindgen "$target_dir/aarch64-apple-ios/release/libkuragari_ffi.a"
rm -rf "$out/KuragariRust.xcframework"
xcodebuild -create-xcframework \
    -library "$target_dir/aarch64-apple-ios/release/libkuragari_ffi.a" -headers "$out/Headers" \
    -library "$target_dir/aarch64-apple-ios-sim/release/libkuragari_ffi.a" -headers "$out/Headers" \
    -output "$out/KuragariRust.xcframework"
