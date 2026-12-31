# Changelog

## 0.5.0 (30 Dec 2026)

- **One native app in Rust.** The interface is drawn with egui on the same graphics device as the engine; the web view,
  Tauri and the web engine are gone. It goes on with the preferences, shows and unsaved work of 0.4.1.
- The output keeps its pace whatever the interface does; files are read ahead.
- DXV plays without conversion, High Quality DXV with its right colours.
- Sound, text, stills, sequences, cameras, recording and snapshots without a browser. Sound effects also work on clips
  that play backwards; pitch follows speed; the reverb is new.
- Any number of output windows; Show FPS and Show Display Info on them.
- 16 bits per channel, a clip's thumbnail from a file, the layer transport controls (View, or Preferences › Interface)
  and Help › Save diagnostic report are there as in 0.4.1. A chosen thumbnail fills the slot without being distorted.
- **Clips start by themselves at a set time**: "Start at a set time…" in the menu of a clip (all selected clips) or of a
  column, or "Start at" in the clip's Triggering part. Choose the day and type the time on the 24-hour clock. The
  next start counts down at the top of the window. The time is saved with the show and works in any deck; the app has to
  be running with the show open. Files are opened 30 s ahead.
- With more than one display, an output that fills a display no longer uses macOS's full screen: with "Displays have
  separate Spaces" off that made the controls disappear. A projector that is pulled out and comes back is filled again.
- The sound of a link can be switched off (Sound, in the clip's Source part).
- **A YouTube or web link as a clip** (macOS): Sources › Add a YouTube or web link. The video fills the clip; a live stream
  starts at the live moment. The page loads ahead while its deck is shown, and its sound follows the clip's and layer's volume.
- **A window of another app as a live clip** (macOS 12.3 and later), such as a browser: Sources › Look for windows. "Cut
  off top" in the clip's Source part leaves out the address bar. macOS asks once for the permission to record the screen.
- The Mac and its displays stay awake while an output is open or a start is to come.
- Resolume's `AdvancedOutput.xml`, which only names a preset, opens that preset.
- With small clips the controls beside a layer's faders no longer run into the layer above.

## 0.4.1 (18–23 Nov 2026)

- **Send to display**: Advanced Output has a "Send to display" button (and one on each screen row); the Output
  menu lists each screen. One click puts the screen full screen on the chosen display, or back in a window.
- Output windows take the keyboard when they open and when the pointer enters, so F and Esc work.
- Installer script makes the disk image itself (Tauri's step sometimes failed with "Resource busy").
- Clean-up: documentation (README, docs/ARCHITECTURE.md, docs/DEVELOPING.md), compiler warnings, the Phase 0
  trial code and debugging probes removed.

## 0.4.0 (15–16 Nov 2026)

- **Native engine (beta)**, chosen in Preferences › Video › Engine: drawing in Rust with wgpu on its own
  thread, driven by the same rules and shaders as the web engine; matches it scene by scene.
  - DXV played straight from the file as BC1 / BC3 textures: no conversion, no cache.
  - H.264, HEVC and ProRes through the bundled ffmpeg.
  - Advanced Output (slices, warps, masks, soft edge) and native output windows.
- Copy, cut and paste of clips work again (macOS passes those keys on as events).
- The Preview Monitor shows a previewed clip whole.
- Help › Save diagnostic report; the status bar shows the build.
- Clips copied while still converting no longer stay blank.
- MIDI library 0.11 (needed by the sound library).

## 0.3.1 (14 Nov 2026)

- Resolume's default keyboard layout built in (Shift + key for the composition, plain keys for the selected
  layer, tempo keys; M / A / V / P as hold-and-move-mouse faders).
- New clips show at their own pixel size (Resize: Original), as in Resolume.
- Resolume import: layer faders start at 100 %; bypassed effects stay bypassed; Levels values carried over.
- Text sources and effects reworked (Text Block, Text Animator presets).
- Composition Monitor clears every frame, so X, B and blackout show black.

## 0.3.0 (12–13 Nov 2026)

- The parts of the Resolume manual that were missing: groups, persistent clips, clip target, 35 blend modes,
  about 40 effects, parameter animation with envelopes, dashboards, Advanced Output warping and masks, DMX
  output (Lumiverse), shortcut options, OSC, Art-Net, SMPTE timecode, Media Manager, recording with sound,
  full Preferences.
- Import of Resolume compositions (`.avc`) and Advanced Output presets (`.xml`); DXV played after a one-time
  conversion with the bundled ffmpeg.
- 14 bugs from the review fixed (projector windows, autosave, Lock Content, BPM sync, crossfader fade, ...).

## 0.2.0 (before 12 Nov 2026)

- First Tauri version: clips, layers, columns, decks, blend modes, crossfader, BPM clock, basic effects and
  Advanced Output.
