#!/bin/bash
# Uses a ui-preview screen the way a person would, on a screen of its own, and takes
# pictures and clips. Needs a built ui-preview, xvfb, xdotool, imagemagick and ffmpeg.
#
#   drive.sh <screen> <WIDTHxHEIGHT> <step>…
#
#   Places are in the size given, also with SLINT_SCALE_FACTOR=2, which draws slowly: wait
#   3 seconds before a shot there.
#
#   key:n  key:ctrl+z   press a key (xdotool's names: Return, Escape, Down, bracketright)
#   hold:Return,1500    hold a key that long, in ms; it repeats like a real one
#   click:x,y  rclick:x,y  double:x,y  move:x,y
#   drag:x,y,x2,y2      pull from here to there and let go
#   wheel:3  wheel:-3   turn the wheel down or up where the pointer is
#   wait:400            ms. Nothing else waits, so steps follow each other at once
#   shot:name           a picture, $OUT/name.png
#   rec:name            record from here to the end or to the next rec:, $OUT/name.mkv
#
# PREVIEW_… variables go in front, as for ui-preview. The first step starts once the
# screen shows something. What ui-preview prints, such as which message was pressed, is
# shown. OUT is /tmp/drive unless set, BIN is target/debug/ui-preview.
set -u
[ $# -ge 2 ] || { sed -n '2,23s/^# \{0,1\}//p' "$0"; exit 2; }
export OUT=${OUT:-/tmp/drive} BIN=${BIN:-target/debug/ui-preview}
[ -x "$BIN" ] || { echo "There is no $BIN. Build it: cargo build --locked --bin ui-preview" >&2; exit 1; }
mkdir -p "$OUT"
export SCALE=${SLINT_SCALE_FACTOR:-1}
export PIXELS=$((${2%x*} * SCALE))x$((${2#*x} * SCALE))

# shellcheck disable=SC2016
exec timeout "${LIMIT:-120}" xvfb-run -a -s "-screen 0 ${PIXELS}x24" bash -c '
"$BIN" "$1" "$2" & app=$!
shift 2
rec=
stop() { [ -z "$rec" ] || { kill -INT "$rec"; wait "$rec"; rec=; }; }
trap "stop 2>/dev/null; kill $app 2>/dev/null" EXIT
ms() { sleep "$(awk "BEGIN { print $1 / 1000 }")"; }
at() { xdotool mousemove $(($1 * SCALE)) $(($2 * SCALE)); ms 20; }
alive() { kill -0 $app 2>/dev/null || { echo "ui-preview stopped by itself $1" >&2; exit 1; }; }

for _ in $(seq 120); do
  alive "at the start"
  shown=$(import -window root -resize 10% -format "%[fx:maxima>0.2]" info: 2>/dev/null)
  [ "$shown" = 1 ] && break
  sleep 0.25
done
[ "$shown" = 1 ] || { echo "Nothing showed up" >&2; exit 1; }
# There is no window manager, so keys go nowhere until the window is told to listen.
win=$(xdotool search --onlyvisible --name . | tail -1)
[ -z "$win" ] || xdotool windowfocus "$win"
# It starts in the middle, over a card. Two moves, or the app does not notice the first.
at 1 1; at 0 0
sleep 1.5

for step in "$@"; do
  IFS=, read -r a b c d <<< "${step#*:}"
  case $step in
    key:*) xdotool key --clearmodifiers "$a" ;;
    hold:*) xdotool keydown "$a"; ms "${b:-1000}"; xdotool keyup "$a" ;;
    click:*) at "$a" "$b"; xdotool click 1 ;;
    rclick:*) at "$a" "$b"; xdotool click 3 ;;
    double:*) at "$a" "$b"; xdotool click --repeat 2 --delay 100 1 ;;
    move:*) at "$a" "$b" ;;
    drag:*)
      at "$a" "$b"; xdotool mousedown 1
      for i in 1 2 3 4 5 6 7 8; do at $((a + (c - a) * i / 8)) $((b + (d - b) * i / 8)); done
      xdotool mouseup 1 ;;
    wheel:-*) xdotool click --repeat "${a#-}" --delay 60 4 ;;
    wheel:*) xdotool click --repeat "$a" --delay 60 5 ;;
    wait:*) ms "$a" ;;
    shot:*) import -window root "$OUT/$a.png" ;;
    rec:*)
      stop
      ffmpeg -nostdin -loglevel error -y -f x11grab -framerate 60 -video_size "$PIXELS" -i "$DISPLAY" "$OUT/$a.mkv" & rec=$!
      ms 700 ;;
    *) echo "Unknown step: $step" >&2; exit 2 ;;
  esac
  alive "after $step"
done
ms 100; alive "at the end"
' _ "$@"
