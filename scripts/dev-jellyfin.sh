#!/usr/bin/env bash
# Start a local Jellyfin test server for Kuragari development.
#
#   scripts/dev-jellyfin.sh          # generate media (once), start server, set up, scan
#   scripts/dev-jellyfin.sh --reset  # remove container + config/cache and start fresh
#
# Result: http://localhost:8096, user "demo" / password "demo",
# libraries "Movies" (/media/movies) and "Shows" (/media/shows).
# Idempotent: re-running skips everything that is already done.
#
# Env overrides: JF_DIR (default ~/jellyfin-dev), JF_PORT (8096),
# JF_IMAGE (jellyfin/jellyfin:latest), DOCKER (default "sudo docker" unless root).
set -euo pipefail

JF_DIR="${JF_DIR:-$HOME/jellyfin-dev}"
JF_PORT="${JF_PORT:-8096}"
JF_IMAGE="${JF_IMAGE:-jellyfin/jellyfin:latest}"
NAME=jellyfin-dev
BASE="http://localhost:${JF_PORT}"
USER_NAME=demo
USER_PW=demo
if [[ -z "${DOCKER:-}" ]]; then
  if [[ $(id -u) -eq 0 ]]; then DOCKER=docker; else DOCKER="sudo docker"; fi
fi
AUTH_BASE='MediaBrowser Client="kuragari-dev", Device="dev-script", DeviceId="kuragari-dev-script", Version="0.1.0"'

log() { printf '\033[1;34m[dev-jellyfin]\033[0m %s\n' "$*"; }
die() { printf '\033[1;31m[dev-jellyfin]\033[0m %s\n' "$*" >&2; exit 1; }

command -v curl >/dev/null || die "curl is required"
command -v python3 >/dev/null || die "python3 is required (JSON parsing)"

json_get() { # json_get <python expr on d>   (reads JSON on stdin)
  python3 -c "import sys,json; d=json.load(sys.stdin); print($1)"
}

if [[ "${1:-}" == "--reset" ]]; then
  log "resetting: removing container and config/cache"
  $DOCKER rm -f "$NAME" >/dev/null 2>&1 || true
  $DOCKER run --rm -v "$JF_DIR:/jf" --entrypoint /bin/sh "$JF_IMAGE" -c 'rm -rf /jf/config /jf/cache' || true
fi

mkdir -p "$JF_DIR/config" "$JF_DIR/cache" "$JF_DIR/media/movies" "$JF_DIR/media/shows"

# ---------------------------------------------------------------- media ----
FFMPEG_MODE=host
if ! command -v ffmpeg >/dev/null; then FFMPEG_MODE=docker; fi

ff() { # ff <args...>  paths must be under $JF_DIR/media (mounted at /media in docker mode)
  if [[ $FFMPEG_MODE == host ]]; then
    ffmpeg -hide_banner -loglevel error -y "$@"
  else
    local args=() a
    for a in "$@"; do args+=("${a//$JF_DIR\/media//media}"); done
    $DOCKER run --rm -u "$(id -u):$(id -g)" -v "$JF_DIR/media:/media" \
      --entrypoint /usr/lib/jellyfin-ffmpeg/ffmpeg "$JF_IMAGE" -hide_banner -loglevel error -y "${args[@]}"
  fi
}

write_srt() { # write_srt <file> <title> <seconds>
  local f=$1 title=$2 secs=$3 i=0 t=0
  : >"$f"
  while (( t + 5 <= secs )); do
    i=$((i + 1))
    printf '%d\n%02d:%02d:%02d,000 --> %02d:%02d:%02d,000\n%s - line %d\n\n' \
      "$i" $((t/3600)) $((t%3600/60)) $((t%60)) $(((t+4)/3600)) $(((t+4)%3600/60)) $(((t+4)%60)) "$title" "$i" >>"$f"
    t=$((t + 10))
  done
}

make_video() { # make_video <out.mkv> <title> <seconds> <with_subs:0|1>
  local out=$1 title=$2 secs=$3 subs=$4
  [[ -s "$out" ]] && return 0
  log "generating $(basename "$out") (${secs}s)"
  mkdir -p "$(dirname "$out")"
  local tmp="${out%.mkv}.tmp.mkv"
  local srt="${out%.mkv}.embedded.srt"
  local sub_in=() sub_map=() sub_meta=()
  if [[ $subs == 1 ]]; then
    write_srt "$srt" "$title" "$secs"
    sub_in=(-i "$srt")
    sub_map=(-map 3:s)
    sub_meta=(-c:s srt -metadata:s:s:0 language=eng -metadata:s:s:0 title="English")
  fi
  ff -f lavfi -i "testsrc2=size=640x360:rate=24:duration=${secs}" \
     -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=${secs}" \
     -f lavfi -i "sine=frequency=660:sample_rate=48000:duration=${secs}" \
     "${sub_in[@]}" \
     -map 0:v -map 1:a -map 2:a "${sub_map[@]}" \
     -c:v libx264 -preset ultrafast -pix_fmt yuv420p -g 48 \
     -c:a aac -b:a 64k -ac 2 \
     -metadata title="$title" \
     -metadata:s:a:0 language=eng -metadata:s:a:0 title="English Stereo" \
     -metadata:s:a:1 language=jpn -metadata:s:a:1 title="Japanese Stereo" \
     "${sub_meta[@]}" \
     "$tmp"
  mv "$tmp" "$out"
  rm -f "$srt"
}

M="$JF_DIR/media/movies"
S="$JF_DIR/media/shows/Test Show (2019)"
make_video "$M/Big Test Movie (2020)/Big Test Movie (2020).mkv" "Big Test Movie" 90 1
[[ -s "$M/Big Test Movie (2020)/Big Test Movie (2020).en.srt" ]] ||
  write_srt "$M/Big Test Movie (2020)/Big Test Movie (2020).en.srt" "External subtitle" 90
make_video "$M/Another Test Movie (2021)/Another Test Movie (2021).mkv" "Another Test Movie" 60 0
for e in 1 2 3; do
  make_video "$S/Season 01/Test Show S01E0$e.mkv" "Test Show S01E0$e" 40 1
done
for e in 1 2; do
  make_video "$S/Season 02/Test Show S02E0$e.mkv" "Test Show S02E0$e" 40 0
done

# ------------------------------------------------------------ container ----
if $DOCKER container inspect "$NAME" >/dev/null 2>&1; then
  state=$($DOCKER container inspect -f '{{.State.Running}}' "$NAME")
else
  state=missing
fi
if [[ $state == missing ]]; then
  log "starting container $NAME on port $JF_PORT"
  $DOCKER run -d --name "$NAME" \
    --user "$(id -u):$(id -g)" \
    -p "${JF_PORT}:8096" \
    -v "$JF_DIR/config:/config" \
    -v "$JF_DIR/cache:/cache" \
    -v "$JF_DIR/media:/media:ro" \
    --restart unless-stopped \
    "$JF_IMAGE" >/dev/null
elif [[ $state == false ]]; then
  log "starting existing container $NAME"
  $DOCKER start "$NAME" >/dev/null
else
  log "container $NAME already running"
fi

log "waiting for the server"
for i in $(seq 1 120); do
  if info=$(curl -fsS "$BASE/System/Info/Public" 2>/dev/null); then break; fi
  sleep 1
  [[ $i == 120 ]] && die "server did not come up; see: $DOCKER logs $NAME"
done
# The server answers before it is fully ready; wait until startup reports done.
for i in $(seq 1 60); do
  if info=$(curl -fsS "$BASE/System/Info/Public" 2>/dev/null) &&
     [[ -n "$(echo "$info" | json_get 'd.get("Version","")')" ]]; then break; fi
  sleep 1
done
log "server version $(echo "$info" | json_get 'd.get("Version")')"

# --------------------------------------------------------------- wizard ----
done_flag=$(echo "$info" | json_get 'd.get("StartupWizardCompleted", False)')
if [[ $done_flag != True ]]; then
  log "running the startup wizard"
  post() { curl -fsS -X POST -H 'Content-Type: application/json' -d "$2" "$BASE$1" >/dev/null; }
  # The first-user endpoint can return 503 for a few seconds while the server finishes booting.
  for i in $(seq 1 30); do curl -fsS "$BASE/Startup/User" >/dev/null 2>&1 && break; sleep 1; done
  post /Startup/Configuration '{"UICulture":"en-US","MetadataCountryCode":"US","PreferredMetadataLanguage":"en"}'
  post /Startup/User "{\"Name\":\"$USER_NAME\",\"Password\":\"$USER_PW\"}"
  post /Startup/RemoteAccess '{"EnableRemoteAccess":true,"EnableAutomaticPortMapping":false}'
  post /Startup/Complete '{}'
else
  log "startup wizard already completed"
fi

# ----------------------------------------------------------------- auth ----
TOKEN=""
for i in $(seq 1 30); do
  if resp=$(curl -fsS -X POST "$BASE/Users/AuthenticateByName" \
      -H 'Content-Type: application/json' -H "Authorization: $AUTH_BASE" \
      -d "{\"Username\":\"$USER_NAME\",\"Pw\":\"$USER_PW\"}" 2>/dev/null); then
    TOKEN=$(echo "$resp" | json_get 'd["AccessToken"]')
    break
  fi
  sleep 1
done
[[ -n $TOKEN ]] || die "could not sign in as $USER_NAME"
AUTH="$AUTH_BASE, Token=\"$TOKEN\""
api() { curl -fsS -H "Authorization: $AUTH" -H 'Content-Type: application/json' "$@"; }

# --------------------------------------------------------- server config --
# The test videos are short; by default Jellyfin only keeps resume points for
# items longer than 5 minutes.
cfg=$(api "$BASE/System/Configuration")
if [[ $(echo "$cfg" | json_get 'd.get("MinResumeDurationSeconds")') != 0 ]]; then
  log "allowing resume points on short videos"
  echo "$cfg" | python3 -c "import sys,json; d=json.load(sys.stdin); d['MinResumeDurationSeconds']=0; print(json.dumps(d))" |
    api -X POST "$BASE/System/Configuration" -d @- >/dev/null
fi

# ------------------------------------------------------------ libraries ----
folders=$(api "$BASE/Library/VirtualFolders")
add_lib() { # add_lib <name> <collectionType> <path>
  if echo "$folders" | python3 -c "import sys,json; sys.exit(0 if any(f.get('Name')=='$1' for f in json.load(sys.stdin)) else 1)"; then
    log "library $1 exists"
    return
  fi
  log "adding library $1 -> $3"
  api -X POST "$BASE/Library/VirtualFolders?name=$1&collectionType=$2&refreshLibrary=false" \
    -d "{\"LibraryOptions\":{\"EnableRealtimeMonitor\":false,\"EnableInternetProviders\":false,\"PathInfos\":[{\"Path\":\"$3\"}]}}" >/dev/null
}
add_lib Movies movies /media/movies
add_lib Shows tvshows /media/shows

log "triggering a library scan"
api -X POST "$BASE/Library/Refresh" >/dev/null

# --------------------------------------------------------- wait for items --
UID_=$(echo "$resp" | json_get 'd["User"]["Id"]')
log "waiting for items (2 movies, 1 series, 5 episodes)"
for i in $(seq 1 180); do
  counts=$(api "$BASE/Items?userId=$UID_&Recursive=true&IncludeItemTypes=Movie,Series,Episode&Limit=0" |
    json_get 'd["TotalRecordCount"]')
  if [[ $counts -ge 8 ]]; then
    # Let the scan task finish (it also extracts media streams / trickplay).
    running=$(api "$BASE/ScheduledTasks?isHidden=false" |
      json_get 'sum(1 for t in d if t.get("Key")=="RefreshLibrary" and t.get("State")!="Idle")')
    [[ $running == 0 ]] && break
  fi
  sleep 2
done
log "items found: $counts"
[[ $counts -ge 8 ]] || die "scan did not find all items in time"

cat <<EOF

Jellyfin dev server ready
  URL:      $BASE
  user:     $USER_NAME / $USER_PW
  run integration tests:
    cd crates/jellyfin && JELLYFIN_TEST_URL=$BASE cargo test
  stop:     $DOCKER stop $NAME      reset: $0 --reset
EOF
