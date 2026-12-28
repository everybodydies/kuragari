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

# Sets $url and $sha256 to the AppImage of the newest release. A comma or a new
# line ends each "key": "value" in GitHub's answer; quotes inside a value have
# a backslash, so the release's notes can't pass for a file.
find_release() {
    answer=$(fetch "$releases") || stop "GitHub has no release of Kuragari, or can't be reached."
    found=$(printf '%s\n' "$answer" | tr ',{}' '\n\n\n' | sed 's/^[[:space:]]*//; s/": *"/" "/' | awk -F'"' '
        $2 == "name" { ours = $4 ~ /-linux-x86_64\.AppImage$/ }
        ours && $2 == "digest" { sub(/^sha256:/, "", $4); sum = $4 }
        ours && $2 == "browser_download_url" { url = $4 }
        END { if (url != "" && sum != "") print sum, url }')
    [ -n "$found" ] || stop "the newest release has no download for Linux."
    sha256=${found%% *}
    url=${found#* }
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
