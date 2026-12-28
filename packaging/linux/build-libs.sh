#!/bin/bash
# Builds libraries for the AppImage from /sources into /opt/kuragari-libs.
# Usage: build-libs.sh <name>...   (names as in sources.txt, in this order)
#
# Everything libmpv needs is linked into libmpv.so itself where possible, with
# its symbols hidden, so that it can't clash with the libraries that the
# system's graphics drivers load into the same process.
set -euo pipefail

prefix=/opt/kuragari-libs
export PKG_CONFIG_PATH=$prefix/lib/pkgconfig:$prefix/share/pkgconfig
export CFLAGS="-O2 -fPIC" CXXFLAGS="-O2 -fPIC"

unpack() {
    src=$(mktemp -d)
    tar xf "$(ls /sources/"$1".tar.*)" -C "$src" --strip-components=1
    cd "$src"
}

meson_install() {
    meson setup _build --prefix="$prefix" --libdir=lib --buildtype=release \
        --default-library=static --wrap-mode=nodownload "$@"
    ninja -C _build install
}

build() {
    unpack "$1"
    case $1 in
        # Looks for certificates in /etc/ssl, which Debian, Ubuntu, Fedora and Arch
        # all have, but leaves the system's own OpenSSL settings alone: they can
        # have options that this build doesn't know.
        openssl)
            ./Configure linux-x86_64 --prefix="$prefix" --libdir=lib --openssldir=/etc/ssl \
                no-shared no-module no-engine no-apps no-tests no-docs no-autoload-config
            make -j"$(nproc)"
            make install_dev
            ;;
        nv-codec-headers) make PREFIX="$prefix" install ;;
        libdrm)
            meson_install -Dintel=disabled -Dradeon=disabled -Damdgpu=disabled \
                -Dnouveau=disabled -Dvmwgfx=disabled -Dcairo-tests=disabled \
                -Dman-pages=disabled -Dvalgrind=disabled -Dtests=false
            ;;
        libdisplay-info) meson_install ;;
        # A shared library: the system's video drivers may use it too. The driver
        # folders are those of Debian and Ubuntu, Fedora, and Arch.
        libva)
            meson_install --default-library=shared --sysconfdir=/etc \
                -Dwith_x11=no -Dwith_glx=no -Dwith_wayland=no -Denable_docs=false \
                -Ddriverdir=/usr/lib/x86_64-linux-gnu/dri:/usr/lib64/dri-nonfree:/usr/lib64/dri-freeworld:/usr/lib64/dri:/usr/lib/dri
            ;;
        dav1d) meson_install -Denable_tools=false -Denable_tests=false ;;
        fribidi) meson_install -Dtests=false -Ddocs=false -Dbin=false ;;
        harfbuzz)
            meson_install --auto-features=disabled -Dsubset=disabled -Draster=disabled \
                -Dvector=disabled -Dgpu=disabled -Dtests=disabled -Ddocs=disabled -Dutilities=disabled
            ;;
        libass)
            ./configure --prefix="$prefix" --disable-shared --enable-static --with-pic \
                --enable-fontconfig --disable-libunibreak
            make -j"$(nproc)" install
            ;;
        libplacebo)
            local part
            for part in Vulkan-Headers fast_float glad jinja markupsafe; do
                mkdir -p "3rdparty/$part"
                tar xf "/sources/placebo-$part.tar.gz" -C "3rdparty/$part" --strip-components=1
            done
            meson_install --auto-features=disabled -Dopengl=enabled -Dgl-proc-addr=disabled \
                -Ddovi=enabled -Ddemos=false
            ;;
        libsndfile)
            ./configure --prefix="$prefix" --disable-shared --enable-static --with-pic \
                --disable-external-libs --disable-mpeg --disable-alsa --disable-sqlite \
                --disable-full-suite
            make -j"$(nproc)" install
            ;;
        # Only the client library. It works with PipeWire as well.
        pulseaudio)
            echo 17.0 >.tarball-version
            meson_install --default-library=shared --auto-features=disabled \
                --sysconfdir=/etc -Ddaemon=false -Dclient=true -Dtests=false -Dman=false \
                -Ddoxygen=false -Ddatabase=simple
            ;;
        # The app's window library loads this by name. A bundled, recent one also
        # reads the newer keyboard files of newer systems.
        libxkbcommon)
            meson_install --default-library=shared -Denable-wayland=false \
                -Denable-tools=false -Denable-docs=false -Denable-xkbregistry=false \
                -Denable-bash-completion=false \
                -Dxkb-config-root=/usr/share/X11/xkb -Dx-locale-root=/usr/share/X11/locale
            ;;
        ffmpeg)
            ./configure --prefix="$prefix" --disable-shared --enable-static --enable-pic \
                --pkg-config-flags=--static --disable-programs --disable-doc \
                --disable-debug --disable-autodetect --disable-avdevice \
                --enable-gpl --enable-version3 \
                --enable-openssl --enable-zlib --enable-iconv --enable-libdav1d \
                --enable-libdrm --enable-vaapi --enable-ffnvcodec --enable-nvdec \
                --enable-cuvid
            make -j"$(nproc)" install
            ;;
        # Only what the app uses: drawing into its window with OpenGL, and sound.
        mpv)
            meson_install --default-library=shared --auto-features=disabled \
                -Dcplayer=false -Dlibmpv=true -Dbuild-date=false -Dgpl=true \
                -Dgl=enabled -Dplain-gl=enabled -Degl=enabled \
                -Ddrm=enabled -Dvaapi=enabled -Dvaapi-drm=enabled \
                -Dcuda-hwaccel=enabled -Dcuda-interop=enabled \
                -Dpulse=enabled -Dalsa=enabled \
                -Dlua=lua5.2 -Duchardet=enabled -Diconv=enabled -Dzlib=enabled \
                -Dvector=enabled \
                -Dc_link_args='-Wl,--exclude-libs,ALL -Wl,-Bsymbolic -static-libstdc++'
            ;;
        *) echo "build-libs.sh: don't know how to build $1" >&2; exit 1 ;;
    esac
    # Every licence file goes into the AppImage. These two only have theirs at the
    # top of their source files.
    local file dest
    case $1 in
        nv-codec-headers) cp include/ffnvcodec/nvEncodeAPI.h LICENSE ;;
        libdrm) cp xf86drm.h LICENSE ;;
    esac
    while read -r file; do
        dest=$prefix/licenses/$1/${file#./}
        mkdir -p "$(dirname "$dest")"
        cp "$file" "$dest"
    done < <(find . -path ./_build -prune -o -type f \
        \( -iname 'COPYING*' -o -iname 'LICENSE*' -o -name Copyright \
           -o -name GPL -o -name LGPL \) -print)
    if [[ ! -d $prefix/licenses/$1 ]]; then
        echo "build-libs.sh: found no licence file in $1" >&2
        exit 1
    fi
    cd /
    rm -rf "$src"
}

for name in "$@"; do
    build "$name"
done
