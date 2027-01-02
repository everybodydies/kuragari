#!/usr/bin/env bash
# A made-up Jellyfin for one round in the simulator: http://127.0.0.1:8134, and
# https://127.0.0.1:8443 with a certificate of its own. mara / harbour signs in.
# Everything is invented, made anew each time, and only reachable from this computer.
#
#   ios/round/start.sh          makes the videos and certificates, then serves until it is ended
#   ios/round/start.sh ready    waits until it answers
#   ios/round/start.sh cert b   gives the HTTPS side another certificate: a, b, expired or othername
#   ios/round/start.sh cert b 8444    the same for the made-up Seerr, whose key is "good"
#   ios/round/start.sh log      what reached the HTTPS side
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
export ROUND="${ROUND:-/tmp/kuragari-round}"
case "${1:-}" in
ready)
    for _ in $(seq 600); do curl -skf https://127.0.0.1:8443/System/Info/Public >/dev/null && exit 0; sleep 1; done
    echo "The made-up server didn't come up." >&2; exit 1 ;;
cert) printf '%s' "$2" >"$ROUND/cert-${3:-8443}"; sleep 1; exit 0 ;;
log) cat "$ROUND/tls.log"; exit 0 ;;
esac

rm -rf "$ROUND"
mkdir -p "$ROUND"/{fs,fs9,fs15,fs24,rq40,certs}
cd "$ROUND"
if ! command -v ffmpeg >/dev/null; then
    # Nothing is installed on a Mac that belongs to somebody.
    [ -n "${GITHUB_ACTIONS:-}" ] || { echo "Needs ffmpeg." >&2; exit 1; }
    HOMEBREW_NO_AUTO_UPDATE=1 brew install -q ffmpeg >&2
fi
# The one of macOS can't set a date of its own.
openssl=openssl
if [ -x /opt/homebrew/opt/openssl@3/bin/openssl ]; then openssl=/opt/homebrew/opt/openssl@3/bin/openssl; fi

python3 - <<'P'
at = lambda s: f"{s // 3600:02d}:{s // 60 % 60:02d}:{s % 60:02d},000"
for name, word in (("en", "EN from {}"), ("long", "I never thought the harbour would look like this again ({}),\nnot after everything that happened to us on the old pier.")):
    open(f"fs9/{name}.srt", "w").write("".join(f"{n + 1}\n{at(n * 4)} --> {at(n * 4 + 4)}\n{word.format(f'{n * 4 // 60}:{n * 4 % 60:02d}')}\n\n" for n in range(225)))
P
cp fs9/long.srt rq40/sub.srt
printf 'Test Harbour' >rq40/name
ff() { ffmpeg -nostdin -v error -y "$@"; }
ff -f lavfi -i "color=c=0x5a4a8a:s=600x900:d=1,format=yuv420p" -frames:v 1 fs/poster.jpg
ff -f lavfi -i "testsrc=s=640x360:r=12:d=900" -f lavfi -i "sine=440:d=900" -f lavfi -i "sine=880:d=900" -i fs9/en.srt -i fs9/long.srt \
    -map 0:v -map 1:a -map 2:a -map 3 -map 4 -c:v libx264 -preset ultrafast -pix_fmt yuv420p -g 24 -c:a aac -ac 2 -c:s srt \
    -metadata:s:a:0 language=eng -metadata:s:a:1 language=jpn -metadata:s:s:0 language=eng -metadata:s:s:1 language=ger fs24/two.mkv
cp fs24/two.mkv fs15/surround.mkv

own() { # name, what it is for, from, until
    "$openssl" req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout "certs/$1.key" -out "certs/$1.pem" \
        -subj "/CN=Harbour" -addext "subjectAltName=$2" -addext "basicConstraints=CA:FALSE" -not_before "$3" -not_after "$4" 2>/dev/null
}
here_too="DNS:localhost,IP:127.0.0.1,IP:::1"
own a "$here_too" 20260101000000Z 20271231000000Z
own b "$here_too" 20260601000000Z 20280601000000Z
own expired "$here_too" 20240101000000Z 20261215000000Z
own othername "DNS:media.example.com" 20260101000000Z 20271231000000Z
printf a >cert-8443
printf a >cert-8444

python3 "$here/server.py" &
server=$!
python3 "$here/songs.py" >songs.log &
songs=$!
python3 "$here/seerr.py" &
trap 'kill $server $songs $! 2>/dev/null' EXIT
python3 "$here/front.py" 7000
