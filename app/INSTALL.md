# Installing Arena Mixer

## macOS (Apple silicon, macOS 11 or newer)

1. Put an ffmpeg in `bin/` (see below) and build the installer: `sh scripts/make-installer.sh`.
2. Open the .dmg and drag **Arena Mixer** onto **Applications**.
3. First start: the app is not notarized by Apple, so macOS refuses it once. Then allow it under System Settings ›
   Privacy & Security › **Open Anyway**.
4. Arena › About Arena Mixer shows the version.

Nothing else has to be installed: the ffmpeg from `bin/` is inside the app.

Everything the app saves lives in `~/Documents/Arena Mixer`. Version 0.5.0 goes on with the preferences, shortcuts,
output setup, shows and unsaved work of 0.4.1.

## Ubuntu (22.04 or newer): not tried yet

`scripts/make-installer-ubuntu.sh`, on an Ubuntu machine, makes `arena-mixer_<version>_<arch>.deb`
(`sudo apt install ./arena-mixer_...deb`). It uses Ubuntu's own ffmpeg.

## Windows: not tried yet

On a Windows machine with Rust: `cargo build --release` makes `target\release\arena_mixer.exe`. Put an `ffmpeg.exe` next
to it, or have one on the PATH. There is no installer yet.

## What needs what

- **DXV files** (Normal and High Quality) play straight from the file, without ffmpeg.
- **Other video, sound and cameras, and recording** go through ffmpeg.
- **Cameras, capture cards, SMPTE timecode in**: macOS asks for camera and microphone permission the first time.
- **OSC** listens on UDP port 7000 and sends to 127.0.0.1:7001 by default; **Art-Net DMX** uses UDP port 6454.
  All are off until switched on in Preferences.
- **Projectors**: Output › *display*, or Advanced Output › **Send to display**, fills a display in one step.
  F and Esc in an output window switch full screen on and off.

## The ffmpeg helper

ffmpeg is not in this repository. It runs as a program of its own; the app looks for it next to itself, then on the PATH.
To put one inside the app, save a static build as `bin/ffmpeg-aarch64-apple-darwin` (`bin/ffmpeg-<target>` for other
computers) before building. Check its licence before passing the installer on: `ffmpeg -L` tells whether that build
may be redistributed.
