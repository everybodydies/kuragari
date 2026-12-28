#!/bin/bash
# Downloads everything in sources.txt into /sources and checks the checksums.
set -euo pipefail

list=$1
mkdir -p /sources
while read -r sum name url; do
    [[ -z $sum || $sum == \#* ]] && continue
    file=/sources/$name
    # Keep the archive type in the name, for whoever unpacks it later.
    case $url in
        *.tar.gz | *.tar.xz) file+=.tar.${url##*.} ;;
    esac
    curl -fsSL --retry 5 --retry-all-errors -o "$file" "$url"
    echo "$sum  $file" | sha256sum --check --quiet
done <"$list"
