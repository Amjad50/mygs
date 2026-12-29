# Building MyGS

MyGS builds on Linux (x86-64). It is developed on Fedora and Arch.

## What you need

- Stable Rust, a C compiler, libclang, `pkg-config`, Python 3.12 or newer, Git and `curl`.
- Development files of GStreamer (with the plugins base and bad), SDL3, libei, libudev, PulseAudio, xkbcommon, Wayland, GTK 3 and
  WebKitGTK 4.1.

Fedora:

```sh
sudo dnf install gcc gcc-c++ clang-devel cmake pkgconf-pkg-config python3 git curl \
  gstreamer1-devel gstreamer1-plugins-base-devel gstreamer1-plugins-bad-free-devel \
  SDL3-devel libei-devel systemd-devel pulseaudio-libs-devel libxkbcommon-devel wayland-devel \
  gtk3-devel webkit2gtk4.1-devel xz-devel
```

Optional: 32-bit glibc and libatomic for `gcc -m32`, for the size reporter of 32-bit games; NVIDIA's CUDA headers (`CUDA_PATH`) for
its encoder.

## Desktop app and host

```sh
cargo build --release                                              # host, store sources, platform
cargo build --release --manifest-path apps/sign-in/Cargo.toml --target-dir target
cargo build --release --manifest-path apps/desktop-native/Cargo.toml --target-dir target
```

`target/release/mygs` is the app. It needs `mygs-sign-in` and the host programs beside it. The desktop app has its own
Cargo workspace, so its graphics libraries stay out of the host's lock file.

## Tests

```sh
cargo test --workspace --no-fail-fast
cargo test --manifest-path apps/desktop-native/Cargo.toml
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings
python3 -m unittest discover -s tools -p 'test_*.py'
python3 -m unittest discover -s apps/desktop/tools -p 'test_*.py'
cd stores/steam/helper && bun install --frozen-lockfile && bun test && bun run check
```

No test needs a store account, a game or a running host. Tests marked `#[ignore]` name the hardware they need. Keep
`TMPDIR` short (`/tmp` is fine): the host refuses a long one, because socket paths have a limit.

GitHub runs all tests for every change. To run a group of them as it does, in a container and without installing anything but
Docker or Podman:

```sh
docker build -t mygs-tests - < .github/Containerfile
IMAGE=mygs-tests .github/test parts     # or host, desktop, tools, steam, style
```

## Android

See [the Android apps](../apps/android/README.md).

## MyNav

MyNav's helper runs inside a Windows game's setup and is cross-built with a pinned LLVM-MinGW:

```sh
rustup target add x86_64-pc-windows-gnullvm
export PATH="$(python3 dependencies/llvm-mingw/fetch.py):$PATH"
cargo build --release --locked -p mss-mynav --target x86_64-pc-windows-gnullvm
```

## Streamscope

```sh
python3 dependencies/gamescope-pts/build.py --output local/runtime/streamscope   # needs what gamescope needs
```

For a release, build it in the build box, as under Packages.

## Store parts

The packages hold no store programs. MyGS downloads them when a store needs them, from the releases of
[components](https://github.com/my-game-station/components). `stores/components.json` names the exact version and SHA-256 of
each part this version uses.

```sh
tools/components.py               # check the list against this source
tools/components.py --build       # build the parts and write their checksums; needs Bun, zstd and the pinned .NET SDK
```

A published part never changes. After a change to the Steam helper or the Steam core, raise that part's version in the list,
build again and publish the part before the release. `tools/release.py` refuses a list that does not match the source.

The results go to `local/`, which git ignores.

## Packages

```sh
tools/build_box.py python3 dependencies/gamescope-pts/build.py --output local/runtime/streamscope
tools/release.py --build --gamescope-runtime local/runtime/streamscope
```

This builds the RPM, the deb, the Arch package, the AppImage, the Flatpak, the tar and the Android apps into `local/dist/`. It needs Docker for
the package tools and the build box.

A program asks for at least the glibc of the system it was built on. The Linux programs of a release are therefore built in
the build box, Ubuntu 26.04 (`dependencies/build-box/Dockerfile`), and not on the machine that makes the release. Streamscope
decides how old it can be: it needs Wayland 1.24, libdrm 2.4.129 and xkbcommon 1.8 from the system. `tools/release.py` refuses
a program that needs a newer glibc than `MAX_GLIBC`.

`packaging/check-system` travels in all of them. The AppImage and the tar's `install.sh` run it to name missing system
packages. It compares the system with what the RPM, the deb and the Arch package ask for, so a new dependency goes into
`packaging/mygs-desktop.spec`, `packaging/PKGBUILD` and `DEB_DEPENDS` in `tools/release.py`, and nowhere else.

The Flatpak (`packaging/flatpak/`) is built from the same files by Flatpak's builder, in an installation of its own in
`~/.cache/mygs-release/flatpak`. The first build downloads several gigabytes there. `tools/flatpak_repo.py` makes a signed
repository from the finished file.

The `aur/` folder beside the packages holds the AUR package `mygs-bin`: `PKGBUILD`, `.SRCINFO` and `mygs-bin.install`. It
downloads the Arch package of the GitHub release and checks its SHA-256, so publish the release first. To try it, run
`makepkg -si` in a copy of that folder.
