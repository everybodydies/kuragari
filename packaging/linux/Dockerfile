# The machine that builds the Linux download: Ubuntu 22.04, so that the result
# runs on every system with glibc 2.35 or newer (Debian 12 has 2.36), with mpv
# and FFmpeg built from source, because 22.04's own are too old for Kuragari.
# build.sh uses it.
ARG BASE=ubuntu:22.04
FROM ${BASE}

ENV DEBIAN_FRONTEND=noninteractive
# libmimalloc and musl are here for their licence texts: they are inside the
# AppImage runtime.
# deb-src: the source of the Ubuntu libraries that are bundled as they are.
RUN sed -i 's/^# deb-src/deb-src/' /etc/apt/sources.list \
 && apt-get update \
 && apt-get install -y --no-install-recommends \
      build-essential ca-certificates curl dpkg-dev file gettext git m4 nasm \
      ninja-build patchelf pkg-config python3-pip squashfs-tools xz-utils zstd \
      bison hwdata libasound2-dev libegl-dev libfontconfig-dev libfreetype-dev \
      libgl-dev liblua5.2-dev libuchardet-dev libx11-dev \
      libmimalloc2.0 libxcb-xkb-dev libxcb1-dev musl zlib1g-dev \
 && mkdir -p /sources/ubuntu && cd /sources/ubuntu \
 && apt-get source --download-only lua5.2 uchardet libxcb \
 && rm -rf /var/lib/apt/lists/* \
 && pip3 install --no-cache-dir meson==1.9.1

COPY fetch-sources.sh sources.txt /packaging/
RUN bash /packaging/fetch-sources.sh /packaging/sources.txt

COPY build-libs.sh /packaging/
RUN bash /packaging/build-libs.sh openssl nv-codec-headers libdrm libdisplay-info \
      libva dav1d fribidi harfbuzz libass libplacebo libsndfile pulseaudio libxkbcommon
RUN bash /packaging/build-libs.sh ffmpeg
RUN bash /packaging/build-libs.sh mpv
# Lets the linker find what libmpv.so needs.
RUN printf '%s\n' /opt/kuragari-libs/lib /opt/kuragari-libs/lib/pulseaudio \
      > /etc/ld.so.conf.d/kuragari-libs.conf \
 && ldconfig

# Last, so that a new Rust doesn't rebuild the libraries.
ARG RUST_VERSION=1.97.0
ENV RUSTUP_HOME=/opt/rustup PATH=/opt/cargo/bin:$PATH
RUN curl -fsSL --retry 5 https://static.rust-lang.org/rustup/dist/x86_64-unknown-linux-gnu/rustup-init -o /tmp/rustup-init \
 && chmod +x /tmp/rustup-init \
 && CARGO_HOME=/opt/cargo /tmp/rustup-init -y --no-modify-path --profile minimal \
      --default-toolchain "$RUST_VERSION" \
 && rm /tmp/rustup-init

ENV PKG_CONFIG_PATH=/opt/kuragari-libs/lib/pkgconfig MPV_LIB_DIR=/opt/kuragari-libs/lib
WORKDIR /src
