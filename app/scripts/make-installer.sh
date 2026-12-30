#!/bin/sh
# Builds the macOS installer: app/Arena Mixer <version>.dmg, with the app and a link to /Applications to drag it onto.
# The app is the program, the ffmpeg helper next to it, Info.plist and the icon.
set -e
cd "$(dirname "$0")/.."

helper=bin/ffmpeg-aarch64-apple-darwin
[ -f "$helper" ] || { echo "Put a static ffmpeg at app/$helper first (see INSTALL.md)." >&2; exit 1; }

cargo build --release

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
app="$stage/Arena Mixer.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/arena_mixer "$app/Contents/MacOS/arena_mixer"
cp "$helper" "$app/Contents/MacOS/ffmpeg"
cp icons/icon.icns "$app/Contents/Resources/icon.icns"
cp Info.plist "$app/Contents/Info.plist"
plutil -replace CFBundleShortVersionString -string "$version" "$app/Contents/Info.plist"
plutil -replace CFBundleVersion -string "$version" "$app/Contents/Info.plist"

# signed for this Mac only (not notarized by Apple); the helper first, then the app around it
codesign --force --sign - "$app/Contents/MacOS/ffmpeg"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"

ln -s /Applications "$stage/Applications"
out="Arena Mixer $version.dmg"
rm -f "$out"
hdiutil create -volname "Arena Mixer" -srcfolder "$stage" -fs HFS+ -format UDZO -imagekey zlib-level=9 "$out" >/dev/null
hdiutil verify "$out" >/dev/null
ls -la "$out"
