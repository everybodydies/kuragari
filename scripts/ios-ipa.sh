#!/usr/bin/env bash
# Builds the iPhone app as a file for signing apps such as Feather, and packs
# the source code of the video player in it, which the GPL asks for. The app is
# unsigned: Feather signs it with the person's own certificate. Needs a Mac
# with Xcode. Writes to target/ios-ipa.
#
#   scripts/ios-ipa.sh
set -euo pipefail
cd "$(dirname "$0")/.."

out="$PWD/target/ios-ipa"
rm -rf "$out"
mkdir -p "$out"
# For scripts/sign-release.sh. Not in the folder, which goes onto the release.
made_from="$PWD/target/ios-ipa-commit"
rm -f "$made_from"
commit="$(git rev-parse HEAD)"
[[ -z "$(git status --porcelain)" ]] || commit="$commit with changes"

# The version of both apps: one release has both. The build number only has to
# grow, so it is the hour in UTC.
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
build="$(date -u +%Y%m%d%H)"

# Compilers write the paths of the source files into the app. Left as they are,
# everyone who gets the file could read the name of this Mac's user.
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/build --remap-path-prefix=$PWD=/kuragari"
export CFLAGS="${CFLAGS:-} -ffile-prefix-map=$HOME=/build"
scripts/ios-rust.sh

# Stripped as for the App Store: debug entries have paths too.
xcodebuild build -quiet \
    -project ios/Kuragari.xcodeproj -scheme Kuragari -configuration Release \
    -destination 'generic/platform=iOS' -derivedDataPath "$out/build" \
    CODE_SIGNING_ALLOWED=NO \
    DEPLOYMENT_POSTPROCESSING=YES STRIP_INSTALLED_PRODUCT=YES \
    MARKETING_VERSION="$version" CURRENT_PROJECT_VERSION="$build" \
    OTHER_SWIFT_FLAGS="\$(inherited) -file-prefix-map $HOME=/build"

# With postprocessing Xcode may put the app elsewhere and leave a link here.
mkdir "$out/Payload"
cp -RL "$out/build/Build/Products/Release-iphoneos/Kuragari.app" "$out/Payload/"
# On GitHub's Macs the user is always "runner", which is nobody's name, and the
# video player in the app was built on one.
if [ -z "${GITHUB_ACTIONS:-}" ] && grep -rlF "$HOME/" "$out/Payload" >&2; then
    echo "These files still contain paths of this Mac ($HOME)." >&2
    exit 1
fi
# The app's About page only links to these.
cp LICENSE THIRD-PARTY-LICENSES.txt "$out/Payload/Kuragari.app/"
(cd "$out" && zip -qryX "Kuragari-$version.ipa" Payload)

scripts/ios-mpv-sources.py "$out/Kuragari-$version-iphone-bundled-sources.tar"
rm -rf "$out/Payload" "$out/build"
echo "$commit" >"$made_from"
echo "Version $version, build $build:"
ls -lh "$out"
