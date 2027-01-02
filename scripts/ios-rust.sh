#!/usr/bin/env bash
# Builds the Rust side of the iOS app: an XCFramework for iPhones and the
# simulator, and the Swift file that calls it. Needs a Mac with Xcode.
#
#   scripts/ios-rust.sh [output folder, default ios/KuragariKit]
#
# "--swift-only" writes just the Swift file and headers, on any system.
# "--simulator-only" leaves out the iPhone's library, which the tests don't need.
set -euo pipefail
cd "$(dirname "$0")/.."

swift_only=false
targets=(aarch64-apple-ios aarch64-apple-ios-sim)
if [ "${1:-}" = "--swift-only" ]; then
    swift_only=true
    shift
elif [ "${1:-}" = "--simulator-only" ]; then
    targets=(aarch64-apple-ios-sim)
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
libraries=()
for target in "${targets[@]}"; do
    rustup target add "$target"
    cargo rustc --locked --release -p kuragari-ffi --lib --crate-type staticlib --target "$target"
    libraries+=(-library "$target_dir/$target/release/libkuragari_ffi.a" -headers "$out/Headers")
done
bindgen "$target_dir/${targets[0]}/release/libkuragari_ffi.a"
rm -rf "$out/KuragariRust.xcframework"
xcodebuild -create-xcframework "${libraries[@]}" -output "$out/KuragariRust.xcframework"
