#!/usr/bin/env bash
# Write THIRD-PARTY-LICENSES.txt: the licenses of the Rust libraries, the font
# and the iPhone app's video player inside Kuragari. Run it after Cargo.lock
# or the iPhone app's player changes and before a release.
#
#   cargo install cargo-about --locked --features cli   # once
#   scripts/licenses.sh
#
# It stops if a library's license isn't on the list in scripts/licenses.toml, or
# if scripts/licenses-iphone-video.txt, which is written by hand, is about
# another version of kuragari-player than the app uses. Its Build/Inputs.lock.json
# names the libraries in it.
set -euo pipefail
cd "$(dirname "$0")/.."

video=scripts/licenses-iphone-video.txt
resolved=ios/Kuragari.xcodeproj/project.xcworkspace/xcshareddata/swiftpm/Package.resolved
player=$(grep -A6 '"identity" : "kuragari-player"' "$resolved" | sed -n 's/.*"version" : "\(.*\)".*/\1/p')
if ! grep -q "^kuragari-player $player - " "$video"; then
    echo "The iPhone app uses kuragari-player $player: check the libraries in $video." >&2
    exit 1
fi

out=$(mktemp)
trap 'rm -f "$out"' EXIT
cargo about generate --workspace --locked --fail --config scripts/licenses.toml \
    --output-file "$out" scripts/licenses.hbs
cat ui/fonts/OFL-Inter.txt >> "$out"
{ echo; cat "$video"; } >> "$out"
cat "$out" > THIRD-PARTY-LICENSES.txt
