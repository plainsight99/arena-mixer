# Architecture

One Rust program. The interface and the engine run on two threads and share one graphics device and one show.

```
 main thread: winit + egui                     engine thread: src/live.rs
 src/main.rs, src/ui/                          every frame, at the pace of the output window (or 60/s):
   draws the interface                           1. rules move the show on       src/rules/
   turns clicks into changes  ── the show ──▶    2. which drawing steps it needs  src/compose.rs
   opens windows              (one lock)         3. pictures for it: video, stills, text, cameras
   shows the engine's pictures ◀── textures ──   4. the card draws them           src/engine/core.rs
                                                 5. output windows, lights, recording
 beside them: control.rs (MIDI, OSC, DMX, timecode), sound/, files read ahead, ffmpeg helpers, disk jobs
```

## The show

`rules::shortcuts::Session` holds everything: the composition (`rules::types::Comp`, saved as JSON), what is playing
(`Runtime`), the output screens and the preferences. Everything that changes what plays goes through functions in
`rules::model` (`trigger`, `clear_layer`, `trigger_column`, ...). The rules know nothing of windows, files or graphics,
so they are tested without any. `M::open` fills in what older files lack.

**The lock on the show is held for a very short time.** No disk work, dialog or waiting inside it: that goes to
`st.jobs` (in order: `line`, beside: `aside`), and the answer comes back as a change to make.

## The interface

Drawing only reads the show; a click collects a closure that runs after drawing (`cx.act`, `cx.edit` when it can be
undone, `cx.state` for the interface's own state). Everything that can be clicked has a unique name
(`clip:0:3`, `menu:Show FPS`), which the tests and `--do` use.

Pictures of the engine (monitors, grid) are used as egui textures: the same memory on the card, nothing is copied.

## A frame

1. `M::update` moves the runtime on; `anim::apply` writes this frame's animated values into the show, and they are put
   back afterwards, so saved files hold the values at rest.
2. `Composer` lists the drawing steps: each layer from bottom to top (source, transform, clip effects, transition,
   layer effects, transform, blend), groups and crossfader buses in buffers of their own, composition effects,
   then the Advanced Output screens. Each step is one shader drawn into a named buffer.
3. `Core::draw` carries the list out. Buffers hold colours multiplied by their alpha, row 0 at the top.

The shaders are GLSL 450 in `src/engine/shaders.json`, each with the layout of its uniform block. They were converted
from 0.4.1's WebGL shaders.

The two threads both hand work to the card. Setting up a window's surface must not overlap with that, so always use
`engine::core::submit` and `configure`.

## Media

| Kind | How |
|---|---|
| DXV Normal and High Quality, with or without alpha | `media/mov.rs` finds each frame, `ahead.rs` reads 1.5 s ahead, `dxv.rs` / `dxv_hq.rs` undo the packing; the result goes to the card as BC textures, never as pixels. Any frame can be shown directly, so backwards and random are free |
| Other video | `media/piped.rs` runs ffmpeg, which writes frames into a pipe; a second one waits at the start so a loop has no gap |
| Stills, sequences, text, cameras | `stock.rs`, made on threads of their own |
| Sound | `sound/`: unpacked by ffmpeg into memory, mixed here, held to the picture's playhead |

## Recording

`record.rs`: the card turns the picture into video form, `fetch.rs` reads it back without waiting, a thread hands
pictures and sound (`sound/tap.rs`) to ffmpeg. Always 30 pictures a second.

## Control

`rules/shortcuts.rs` maps sources (`key:Shift+KeyB`, `midi:n:0:36`, `dmx:12`, `osc:/composition/...`) to targets
(`clip:0:3`, `layer:1:opacity`, ...) with options. `rules/oscmap.rs` translates Resolume's OSC addresses.
SMPTE timecode is decoded from a sound input (`rules/ltc.rs`).
