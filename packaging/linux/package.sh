#!/bin/bash
# Builds Kuragari and packs it as an AppImage. Runs inside the image from the
# Dockerfile here, in the repository's root; start it with build.sh.
# Usage: package.sh <version>
#
# Writes to target/appimage/dist:
#   kuragari-<version>-linux-x86_64.AppImage   the download
#   kuragari-<version>-bundled-sources.tar     the source of what it bundles
set -euo pipefail

version=$1
libs=/opt/kuragari-libs
system=/usr/lib/x86_64-linux-gnu
out=target/appimage
app=$out/AppDir
dist=$out/dist

# The oldest C and C++ libraries it has to run with: Ubuntu 22.04's.
max_glibc=2.35
max_glibcxx=3.4.30

# Used from the system, not bundled. The graphics, X11 and Wayland libraries
# belong to its drivers, and fontconfig and ALSA to its settings. A desktop
# system has all of them.
from_system='^(ld-linux-x86-64|libc|libm|libdl|libpthread|librt|libgcc_s|libstdc\+\+|libz|libEGL|libdrm|libasound|libfontconfig|libfreetype|libxcb)\.so\.'

cargo build --release --locked --bin kuragari --target-dir "$out"

rm -rf "$app" "$dist"
mkdir -p "$dist"

install -Dm755 "$out/release/kuragari" "$app/usr/bin/kuragari"
for lib in "$libs"/lib/{libmpv.so.2,libva.so.2,libva-drm.so.2,libpulse.so.0} \
    "$libs"/lib/pulseaudio/libpulsecommon-*.so \
    "$libs"/lib/{libxkbcommon.so.0,libxkbcommon-x11.so.0} \
    "$system"/{libxcb-xkb.so.1,liblua5.2.so.0,libuchardet.so.0}; do
    install -Dm755 "$lib" "$app/usr/lib/${lib##*/}"
done
strip --strip-unneeded "$app"/usr/lib/*
# Found next to the program, without LD_LIBRARY_PATH: that would also reach the
# browser that Kuragari opens for signing in.
patchelf --set-rpath '$ORIGIN/../lib' "$app/usr/bin/kuragari"
for lib in "$app"/usr/lib/*; do
    patchelf --set-rpath '$ORIGIN' "$lib"
done

install -Dm644 assets/kuragari.desktop "$app/usr/share/applications/kuragari.desktop"
install -Dm644 assets/logo/kuragari-app-icon.svg \
    "$app/usr/share/icons/hicolor/scalable/apps/kuragari.svg"
install -Dm644 assets/logo/app-icon-256.png \
    "$app/usr/share/icons/hicolor/256x256/apps/kuragari.png"
# Not a link: the process would show up as "AppRun".
cat >"$app/AppRun" <<'RUN'
#!/bin/sh
exec "${0%/*}/usr/bin/kuragari" "$@"
RUN
chmod 755 "$app/AppRun"
ln -s usr/share/applications/kuragari.desktop "$app/kuragari.desktop"
ln -s usr/share/icons/hicolor/256x256/apps/kuragari.png "$app/kuragari.png"
ln -s kuragari.png "$app/.DirIcon"

licenses=$app/usr/share/licenses
mkdir -p "$licenses/kuragari"
for file in LICENSE* THIRD-PARTY-LICENSES.txt; do
    if [[ -f $file ]]; then cp "$file" "$licenses/kuragari/"; fi
done
cp -R "$libs/licenses/." "$licenses/"
# The last four are in the AppImage runtime.
for package in liblua5.2-0 libuchardet0 libxcb-xkb1 libstdc++-11-dev \
    libmimalloc2.0 musl zlib1g zstd; do
    install -Dm644 "/usr/share/doc/$package/copyright" "$licenses/$package/copyright"
done

for name in appimage-runtime runtime-libfuse runtime-squashfuse; do
    mkdir -p "$licenses/$name"
    tar xf /sources/$name.tar.* -C "$licenses/$name" --strip-components=1 \
        --wildcards '*/LICENSE'
done
tar xf /sources/runtime-libfuse.tar.xz -C "$licenses/runtime-libfuse" \
    --strip-components=1 --wildcards '*/LGPL2.txt'

# Would it start elsewhere? Checked here, because a library that is missing or
# too new only shows on somebody else's computer.
failed=0
newest() { # <file> <prefix>: the newest version of these symbols that it asks for
    objdump -T "$1" | grep -o "$2_[0-9][0-9.]*" | sed "s/$2_//" | sort -Vu | tail -n 1 || true
}
for file in "$app/usr/bin/kuragari" "$app"/usr/lib/*; do
    for limit in "GLIBC $max_glibc" "GLIBCXX $max_glibcxx"; do
        read -r prefix max <<<"$limit"
        got=$(newest "$file" "$prefix")
        if [[ $(printf '%s\n' "$got" "$max" | sort -V | tail -n 1) != "$max" ]]; then
            echo "error: ${file##*/} needs ${prefix}_$got, newer than $max" >&2
            failed=1
        fi
    done
    while read -r needed; do
        if [[ ! -e $app/usr/lib/$needed && ! $needed =~ $from_system ]]; then
            echo "error: ${file##*/} needs $needed, which is not bundled" >&2
            failed=1
        fi
    done < <(objdump -p "$file" | awk '$1 == "NEEDED" { print $2 }')
done
((failed == 0))

# An AppImage is the runtime followed by a squashfs of the folder.
image=$dist/kuragari-$version-linux-x86_64.AppImage
mksquashfs "$app" "$out/app.squashfs" -noappend -root-owned -quiet -no-progress \
    -comp zstd -Xcompression-level 19
cat /sources/runtime-x86_64 "$out/app.squashfs" >"$image"
chmod +x "$image"
rm "$out/app.squashfs"

tar cf "$dist/kuragari-$version-bundled-sources.tar" \
    --transform "s,^,kuragari-$version-bundled-sources/," \
    --exclude runtime-x86_64 -C / sources -C "$PWD" packaging/linux
ls -lh "$dist"
