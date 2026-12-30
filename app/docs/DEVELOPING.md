# Developing

## Build rules

**Release builds only**: `cargo build --release`, `cargo test --release`. The project keeps one build folder,
`target/release`.

## Tests

`cargo test --release` runs everything that needs no files of your own (213 tests, about 5 seconds): the rules
against shows recorded with 0.4.1, drawing steps and pictures against 0.4.1's web renderer, the interface by clicking
through it, sound, recording, OSC over a real port. Some need a graphics card and an ffmpeg on the PATH.

Tests with real files are run by name:

```sh
export ARENA_FFMPEG="$PWD/bin/ffmpeg-aarch64-apple-darwin"
ARENA_DXV_FILES="a.mov:b.mov" cargo test --release dxv_matches_ffmpeg -- --ignored --nocapture
ARENA_HQ_FILES="a.mov" cargo test --release high_quality_dxv -- --ignored --nocapture
ARENA_VIDEO_FILES="a.mp4:b.mov" cargo test --release piped_plays -- --ignored --nocapture
```

## Check runs

```sh
./target/release/arena_mixer [--comp <show.json> | --clips <folder with DXV>] [--data <folder>]
    [--do "click deck:1" --do "right clip:0:0" ...] [--screenshot out.png] [--bench <seconds>] [--stall]
```

- `--screenshot` saves a picture of the window and quits; `--bench` measures the frames of interface and engine.
- `--do` clicks (`click`, `right`, `over`) something by its name in `src/ui` first.
- Without `--data`, a check run neither reads nor writes preferences or shows, and leaves MIDI and the network alone.
- Look at the computer's load (`uptime`) before believing a long frame. Run measurements one after another.

## The installer

`sh scripts/make-installer.sh` makes `app/Arena Mixer <version>.dmg`. The version is in `Cargo.toml` only. The app isn't
notarized. `scripts/make-installer-ubuntu.sh` has not been tried.

Whether the code still compiles for the others (`rustup target add` first; Linux also needs its `alsa.pc`):
`CARGO_TARGET_DIR=<temporary folder> cargo check --release --target x86_64-pc-windows-msvc`.

## Known traps

- **Synthetic keystrokes go to the frontmost app.** Test keys inside the app.
- **Newer versions of ffmpeg convert colours** when only the output is labelled: label what goes in and what comes out.
- **ffmpeg's RGB from High Quality DXV is wrong** (it ignores YCoCg); compare its planes, not its colours.
- **The Metal back end spaces arrays in uniform blocks differently** from the standard; the shaders declare arrays as
  `vec4` elements for that reason.
- **Preferences are shared with 0.4.1**: unknown entries are kept as they were, so the old version can still read them.
