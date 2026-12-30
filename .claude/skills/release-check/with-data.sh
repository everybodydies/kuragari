#!/usr/bin/env bash
# Runs Kuragari on Linux with data and a keyring of its own in FOLDER, never with yours.
# Start the old version with it, sign in and quit, then start the new one with the same
# folder: it finds what the old one left, sign-ins included.
#
#   with-data.sh FOLDER ./kuragari-0.10.0-x86_64.AppImage
#   with-data.sh FOLDER target/debug/kuragari
#
# Needs gnome-keyring and dbus-run-session. Without a screen it starts one, which also needs
# xvfb, openbox and libxkbcommon-x11-0:
#   SHOT=/tmp/now.png    keeps saving what is on it there, every 2 seconds (ImageMagick)
#   DISPLAY=<the number it prints> xdotool ...    clicks and types in it
# To keep a state, copy FOLDER while the app is closed: a newer version changes it. Run the
# copy at the old path, with the original moved away: downloads are saved with their full
# path, so a copy elsewhere would write to and delete the files of the original.
set -euo pipefail

[[ $# -ge 2 ]] || { sed -n '2,/^set/{/^set/d;s/^# \{0,1\}//;p}' "$0"; exit 1; }
mkdir -p "$1/runtime"
folder=$(cd "$1" && pwd)
shift
chmod 700 "$folder/runtime"
program=$(command -v "$1") || { echo "There is no $1" >&2; exit 1; }
program=$(realpath "$program")
shift

if [[ -z "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]]; then
    screen=$(mktemp)
    Xvfb -displayfd 3 -screen 0 1440x900x24 +extension GLX 3>"$screen" 2>/dev/null &
    xvfb=$!
    until [[ -s "$screen" ]]; do kill -0 $xvfb; sleep 0.1; done
    DISPLAY=:$(<"$screen")
    export DISPLAY
    rm -f "$screen"
    echo "Screen: DISPLAY=$DISPLAY"
    # Without a window manager no field takes any typing.
    openbox >/dev/null 2>&1 &
    trap 'kill $xvfb ${shots:-} 2>/dev/null || true' EXIT
    if [[ -n "${SHOT:-}" ]]; then
        # Or the picture of the last run looks like one of this run that didn't start.
        rm -f "$SHOT"
        while sleep 2; do import -window root "$SHOT.part.png" && mv "$SHOT.part.png" "$SHOT"; done 2>/dev/null &
        shots=$!
    fi
fi

# Both are looked up in folders that change below.
if [[ -n "${WAYLAND_DISPLAY:-}" && "$WAYLAND_DISPLAY" != /* ]]; then
    export WAYLAND_DISPLAY="${XDG_RUNTIME_DIR:-/run/user/$UID}/$WAYLAND_DISPLAY"
fi
export XAUTHORITY="${XAUTHORITY:-$HOME/.Xauthority}"

# A desktop's own folders would lead back to the real data.
unset XDG_DATA_HOME XDG_CONFIG_HOME XDG_CACHE_HOME XDG_STATE_HOME DBUS_SESSION_BUS_ADDRESS
export HOME="$folder" XDG_RUNTIME_DIR="$folder/runtime" PROGRAM="$program"
cd "$folder"
dbus-run-session -- bash -c '
    echo test | gnome-keyring-daemon --unlock --components=secrets >/dev/null
    "$PROGRAM" "$@"
' kuragari "$@"
