#!/bin/sh
# Installs the newest release of Kuragari for the user who runs it, and adds it
# to the app menu. Run it again to update or repair.
#
#   curl -fsSL https://raw.githubusercontent.com/everybodydies/kuragari/main/scripts/install-linux.sh | sh
#
# To remove Kuragari, put  -s -- --uninstall  after sh. Needs no root.
#
# Kuragari then updates itself in ~/.local/bin/kuragari (src/updates.rs), so
# keep that place and the one in the user guide the same.
set -eu

# A test server has no certificate.
protocols=${KURAGARI_UPDATES_API:+http,}https
releases=${KURAGARI_UPDATES_API:-https://api.github.com/repos/everybodydies/kuragari/releases/latest}
# The public halves of the keys that a release may be signed with, with a space
# between them: the ones in src/updates/signature.rs.
keys=${KURAGARI_UPDATES_KEY:-"RWTijMg3+bV/VDkhXowMbkJelQDy18tV++0xOPeMGBBHbmpG9R1wnI+S"}
app=$HOME/.local/bin/kuragari
data=${XDG_DATA_HOME:-$HOME/.local/share}
menu=$data/applications/kuragari.desktop
icons=$data/icons/hicolor
work=

say() { printf '%s\n' "$*"; }
stop() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}
has() { command -v "$1" >/dev/null 2>&1; }

# Prints what is at an address. Only curl can refuse a redirect without https.
fetch() {
    if has curl; then curl -fsSL --proto "=$protocols" "$1"; else wget -qO- "$1"; fi
}

check_system() {
    [ "$(uname -s) $(uname -m)" = "Linux x86_64" ] ||
        stop "Kuragari's download is for 64-bit PCs (x86_64) with Linux."
    has curl || has wget || stop "this needs curl or wget."
    has sha256sum || stop "this needs sha256sum."
    has openssl || stop "this needs openssl, to check who made the download. Install your system's openssl package."
    openssl pkeyutl -help 2>&1 | grep -q -e -rawin || stop "this needs OpenSSL 3 or newer, to check who made the download."
    glibc=$(getconf GNU_LIBC_VERSION 2>/dev/null | sed 's/^glibc //') || glibc=
    [ -n "$glibc" ] || stop "Kuragari needs a system with glibc, which this one doesn't have."
    oldest=$(printf '%s\n' 2.35 "$glibc" | sort -V | head -n 1)
    [ "$oldest" = 2.35 ] ||
        stop "Kuragari needs glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36), and this system has $glibc."
    # Two copies would share their settings, and one would grow old.
    for packaged in /usr/bin/kuragari /opt/kuragari; do
        [ ! -e "$packaged" ] || stop "a package has installed Kuragari already ($packaged). Update it with your package manager."
    done
}

# Sets $url, $sha256, $signature and $name to the AppImage of the newest release
# and its signature. A comma or a new line ends each "key": "value" in GitHub's
# answer; quotes inside a value have a backslash, so the release's notes can't
# pass for a file.
find_release() {
    answer=$(fetch "$releases") || stop "GitHub has no release of Kuragari, or can't be reached."
    found=$(printf '%s\n' "$answer" | tr ',{}' '\n\n\n' | sed 's/^[[:space:]]*//; s/": *"/" "/' | awk -F'"' '
        $2 == "tag_name" { tag = $4 }
        $2 == "name" { file = $4 }
        $2 == "digest" { sub(/^sha256:/, "", $4); sums[file] = $4 }
        $2 == "browser_download_url" { urls[file] = $4 }
        END {
            name = "kuragari-" tag "-linux-x86_64.AppImage"
            if (urls[name] != "" && sums[name] != "") print name, sums[name], urls[name], urls[name ".minisig"]
        }')
    [ -n "$found" ] || stop "the newest release has no download for Linux."
    read -r name sha256 url signature <<END
$found
END
    [ -n "$signature" ] || stop "the newest release isn't signed by Kuragari's maker, so it wasn't installed. Don't install it by hand either."
}

# Whether file $1 is what signature file $2 was made for, by one of our keys and
# under the name $3. minisign's format, checked with OpenSSL because hardly any
# system has minisign: https://jedisct1.github.io/minisign/#signature-format
signed() {
    sed -n 2p "$2" | base64 -d >"$work/line" 2>/dev/null || return 1
    [ "$(wc -c <"$work/line")" -eq 74 ] && [ "$(head -c 2 "$work/line")" = ED ] || return 1
    tail -c 64 "$work/line" >"$work/sig"
    [ "$(sed -n 3p "$2")" = "trusted comment: $3" ] || return 1
    sed -n 4p "$2" | base64 -d >"$work/sig-name" 2>/dev/null || return 1
    openssl dgst -blake2b512 -binary "$1" >"$work/hash" || return 1
    { cat "$work/sig" && printf '%s' "$3"; } >"$work/named" || return 1
    for key in $keys; do
        # What tells OpenSSL that an Ed25519 key follows.
        { printf '\060\052\060\005\006\003\053\145\160\003\041\000' &&
            printf '%s' "$key" | base64 -d | tail -c 32; } >"$work/key" || return 1
        if by_key "$work/hash" "$work/sig" && by_key "$work/named" "$work/sig-name"; then return 0; fi
    done
    return 1
}
by_key() {
    openssl pkeyutl -verify -pubin -keyform DER -inkey "$work/key" -rawin -in "$1" -sigfile "$2" >/dev/null 2>&1
}

install_app() {
    check_system
    find_release
    mkdir -p "${app%/*}"
    # In the same folder, so that it takes the old one's place in one step, also
    # while Kuragari runs.
    work=$(mktemp -d "${app%/*}/.kuragari-install.XXXXXX")
    say "Downloading ${url##*/}"
    fetch "$url" >"$work/kuragari" || stop "the download failed."
    printf '%s  %s\n' "$sha256" "$work/kuragari" | sha256sum -c - >/dev/null 2>&1 ||
        stop "the download arrived damaged. Try again."
    fetch "$signature" >"$work/signature" || stop "the download failed."
    signed "$work/kuragari" "$work/signature" "$name" ||
        stop "the download isn't signed by Kuragari's maker, so it wasn't installed. Don't install it by hand either."
    chmod 755 "$work/kuragari"

    (cd "$work" && ./kuragari --appimage-extract 'usr/share/*' >/dev/null) || stop "the download couldn't be unpacked."
    share=$work/squashfs-root/usr/share
    mkdir -p "${menu%/*}"
    (cd "$share/icons/hicolor" && find . -name 'kuragari.*') | while read -r icon; do
        mkdir -p "$icons/${icon%/*}"
        cp "$share/icons/hicolor/$icon" "$icons/$icon"
    done
    # The menu doesn't always look in ~/.local/bin.
    sed "s|^Exec=.*|Exec=\"$(printf '%s' "$app" | sed 's/[&|\\]/\\&/g')\"|" \
        "$share/applications/kuragari.desktop" >"$menu"
    mv -f "$work/kuragari" "$app"
    refresh_menu

    say "Kuragari is installed. Open it from your app menu, or run $app"
    has fusermount3 || has fusermount ||
        say "First install your system's fuse3 package: Kuragari can't start without it."
}

uninstall() {
    rm -f "$app" "$menu"
    if [ -d "$icons" ]; then find "$icons" -name 'kuragari.*' -path '*/apps/*' -exec rm -f {} +; fi
    refresh_menu
    say "Kuragari is removed. Its settings, lists and downloads are still in $data/kuragari"
}

refresh_menu() {
    if has update-desktop-database; then update-desktop-database "${menu%/*}" >/dev/null 2>&1 || true; fi
}

# Nothing runs before the last line, in case the script arrives cut off.
main() {
    trap 'if [ -n "$work" ]; then rm -rf "$work"; fi' EXIT
    trap 'exit 1' INT TERM HUP
    case ${1:-} in
        '') install_app ;;
        --uninstall) uninstall ;;
        *) stop "unknown option $1. There is only --uninstall." ;;
    esac
}

main "$@"
