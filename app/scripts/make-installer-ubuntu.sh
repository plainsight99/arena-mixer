#!/bin/sh
# Builds the Ubuntu package on an Ubuntu 22.04 / 24.04 machine: app/arena-mixer_<version>_<arch>.deb
# (sudo apt install ./that.deb). NOT TRIED YET since 0.5.0: so far the code was only compiled for Linux.
set -e
cd "$(dirname "$0")/.."
sudo apt-get update
sudo apt-get install -y build-essential curl pkg-config libasound2-dev
command -v cargo >/dev/null || { curl https://sh.rustup.rs -sSf | sh -s -- -y; . "$HOME/.cargo/env"; }
cargo build --release

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
arch=$(dpkg --print-architecture)
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
chmod 755 "$stage"
install -Dm755 target/release/arena_mixer "$stage/usr/bin/arena_mixer"
install -Dm644 icons/128x128.png "$stage/usr/share/icons/hicolor/128x128/apps/arena-mixer.png"
mkdir -p "$stage/usr/share/applications" "$stage/DEBIAN"
cat > "$stage/usr/share/applications/arena-mixer.desktop" <<END
[Desktop Entry]
Type=Application
Name=Arena Mixer
Comment=VJ mixer
Exec=arena_mixer
Icon=arena-mixer
Categories=AudioVideo;Video;
END
# ffmpeg comes from Ubuntu itself here
cat > "$stage/DEBIAN/control" <<END
Package: arena-mixer
Version: $version
Architecture: $arch
Maintainer: Arena Mixer <none@localhost>
Section: video
Depends: ffmpeg, libasound2 | libasound2t64, libvulkan1, mesa-vulkan-drivers, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libx11-6, libx11-xcb1, libxcursor1, libxi6, xdg-desktop-portal
Description: VJ mixer for live shows and projection mapping
END
dpkg-deb --build --root-owner-group "$stage" "arena-mixer_${version}_${arch}.deb"
