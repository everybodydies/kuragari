#!/bin/bash
# Builds the Linux download on any computer with Docker:
#   packaging/linux/build.sh [version]
# The result is in target/appimage/dist. The first run takes a while, because it
# compiles FFmpeg and mpv; after that they come from Docker's cache.
#
# SKIP_IMAGE=1 uses the kuragari-linux-build image that is already there.
set -euo pipefail
cd "$(dirname "$0")/../.."

if [[ -z ${SKIP_IMAGE:-} ]]; then
    docker build -t kuragari-linux-build packaging/linux
fi
mkdir -p target/appimage
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:/src" \
    -e HOME=/tmp -e CARGO_HOME=/src/target/appimage/cargo-home -e CARGO_TERM_COLOR \
    -e CARGO_PROFILE_RELEASE_LTO \
    -e KURAGARI_SIMKL_CLIENT_ID -e KURAGARI_ANILIST_CLIENT_ID \
    kuragari-linux-build bash packaging/linux/package.sh "${1:-dev}"
