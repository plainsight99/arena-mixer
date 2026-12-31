# Arena Mixer

A VJ mixer for live shows and projection mapping, built to work the way Resolume Arena does: clips in
layers and columns, decks, blend modes, a crossfader, a BPM clock, effects, parameter animation, Advanced
Output (slices, warping, edge blending, masks, lights) and control by keyboard, MIDI, OSC, DMX and timecode.
It opens Resolume compositions (`.avc`) and Advanced Output presets (`.xml`), and plays DXV video.

A native app in Rust: no Electron, and no web view except for clips that show a link. Version 0.5.0. macOS on Apple silicon is the
tested platform; for Windows and Linux the code compiles, but nobody has run it there yet.

## Quick start

```sh
cd app
cargo build --release                 # the app
./target/release/arena_mixer          # run it
cargo test --release                  # 223 tests
sh scripts/make-installer.sh          # -> app/Arena Mixer 0.5.0.dmg
```

Needs only Rust (stable). For video other than DXV, sound, cameras and recording it also needs an
ffmpeg on the PATH or in `bin/`; see [INSTALL.md](INSTALL.md). More in [docs/DEVELOPING.md](docs/DEVELOPING.md).

## Folders

| Path | What |
|---|---|
| `src/main.rs` | Start, windows, check runs |
| `src/ui/` | The interface (egui) |
| `src/rules/` | The rules: what plays, when, how it moves; shortcuts; Resolume import. No graphics, no files |
| `src/live.rs`, `src/compose.rs` | The engine's thread, and which drawing steps a frame needs |
| `src/engine/` | Drawing on the graphics card (wgpu), the shaders, DXV / QuickTime readers, video through ffmpeg |
| `src/sound/` | Sound: unpacking, mixing, effects, output |
| `src/stock.rs`, `still.rs`, `words.rs`, `camera.rs` | Stills, image sequences, text, cameras, windows of other apps |
| `src/record.rs`, `src/fetch.rs` | Recording and snapshots; reading pictures back from the card |
| `src/control.rs`, `osc.rs`, `artnet.rs` | MIDI, OSC, Art-Net DMX, timecode |
| `src/files.rs` | Preferences, saved shows, looking for media |
| `src/testdata/`, `src/rules/testdata/` | Recordings of 0.4.1 the tests compare with |
| `scripts/` | Installers |
| `bin/` | Where your own ffmpeg goes to be put inside the app; not in git |
| `MECHANICS.md`, `mechanics.json` | The reference for the rules and numbers, with where each came from |

## Where the app keeps things

Everything lives in `~/Documents/Arena Mixer/`:

| Folder | Contents |
|---|---|
| `Compositions/` | Saved compositions (`.json`), plus `.autosave.json` for unsaved work |
| `Recorded/` | Recordings and snapshots |
| `Preferences/` | `settings.json`, `advanced_output.json`, and folders with presets |
| `Cache/` | Left over from 0.4.1 (converted copies of DXV files); not used any more |

## Documents

- [INSTALL.md](INSTALL.md): installing, what needs what.
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): threads, a frame, media, sound, recording.
- [docs/DEVELOPING.md](docs/DEVELOPING.md): building, testing, check runs, the installer, known traps.
- [CHANGELOG.md](CHANGELOG.md): what changed in each version.

## Licence

MIT, see [LICENSE](LICENSE). The Inter font in `assets/fonts/` has its own licence (SIL Open Font License,
`OFL-Inter.txt`). Arena Mixer is an independent project, not made or endorsed by Resolume.
