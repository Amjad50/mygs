# What the Linux programs of a release are built in. A program asks for the glibc of the system it was built on, so
# this is an old one on purpose: the oldest supported system with the Wayland, libdrm and xkbcommon that Streamscope
# needs. A newer base leaves people behind; change MAX_GLIBC in tools/release.py with it.
# SDL2 is the one on top of SDL3: the other one needs X11 libraries that a Fedora does not have.
FROM rust:1.99.0-slim-trixie@sha256:458b145eb2406e832adc9c9536d487c5d264401a4ce63adbeced3fe91292616c AS rust

# Streamscope's protocol files need a newer wayland-scanner. Only this tool is newer: the newer libraries would raise
# what the programs need.
FROM ubuntu:26.04 AS scanner
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl gcc libexpat1-dev meson pkg-config xz-utils
RUN curl -fsSLo /wayland.tar.xz https://gitlab.freedesktop.org/wayland/wayland/-/releases/1.26.0/downloads/wayland-1.26.0.tar.xz \
    && echo '64176eaa46e4969903e286f8e5ef8331affc17fdf03ac9b58381d2b23162b7a3  /wayland.tar.xz' | sha256sum -c \
    && mkdir /source && tar -xf /wayland.tar.xz -C /source --strip-components=1 \
    && meson setup /build /source -Dlibraries=false -Dtests=false -Ddocumentation=false -Ddtd_validation=false \
    && meson compile -C /build

FROM ubuntu:26.04
COPY --from=rust /usr/local/rustup /usr/local/rustup
COPY --from=rust /usr/local/cargo /usr/local/cargo
ENV RUSTUP_HOME=/usr/local/rustup PATH=/usr/local/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    build-essential gcc-multilib ca-certificates cmake curl git libclang-dev ninja-build pkg-config \
    python3 python3-venv glslang-tools hwdata \
    libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev libgstreamer-plugins-bad1.0-dev libva-dev \
    libsdl3-dev libei-dev libeis-dev libudev-dev libpulse-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
    libgtk-3-dev libwebkit2gtk-4.1-dev liblzma-dev libasound2-dev libdbus-1-dev \
    libcap-dev libdecor-0-dev libdrm-dev libgbm-dev libinput-dev liblcms2-dev \
    libluajit-5.1-dev libpipewire-0.3-dev libpixman-1-dev libsdl2-compat-dev libseat-dev libsystemd-dev libvulkan-dev \
    libx11-dev libx11-xcb-dev libxcb1-dev libxcb-composite0-dev libxcb-dri3-dev libxcb-errors-dev libxcb-ewmh-dev \
    libxcb-icccm4-dev libxcb-present-dev libxcb-render-util0-dev libxcb-res0-dev libxcb-shm0-dev libxcb-xfixes0-dev \
    libxcb-xinput-dev libxcomposite-dev libxcursor-dev libxdamage-dev libxext-dev libxfixes-dev libxi-dev libxmu-dev \
    libxrandr-dev libxrender-dev libxres-dev libxtst-dev libxxf86vm-dev libyyjson-dev xwayland \
    && rm -rf /var/lib/apt/lists/*
COPY --from=scanner /build/src/wayland-scanner /usr/bin/wayland-scanner
# Without these the build goes on and leaves out parts of the GPU path.
RUN pkg-config --print-errors gstreamer-va-1.0 gstreamer-cuda-1.0
