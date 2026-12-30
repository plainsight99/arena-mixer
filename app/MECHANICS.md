# Mechanics sheet — Arena rebuild

Sources: the Arena binary (`Arena.app/Contents/MacOS/Arena`, arm64, stripped), its bundled
example composition (`default/Example.avc`), help text (`docs/help/English.xml`), UI string
table (`docs/gui/English.txt`) and REST schema (`rest/docs/schemas/*.yaml`).
Nothing here is pasted code; formulas are restated in my own words.

**Where it lives:** numbers in `src/rules/constants.rs`; blend mixer, generators, effects and the slice/soft-edge
pass as shaders in `src/engine/shaders.json`; crossfader curves, tempo, play modes, autopilot and beat snap in
`src/rules/model.rs`. How the parts fit: `docs/ARCHITECTURE.md`.

## Composition
| Value | Number | Source |
|---|---|---|
| Layers | 3 | Example.avc `numLayers="3"` |
| Columns | 9 | Example.avc `numColumns="9"` |
| Decks | 4 | Example.avc `numDecks="4"` (Footage, Audio Visual, Generators, Wire) |
| Composition size | 1280 × 720 | Example.avc `CompositionInfo width/height` |
| Master opacity | 0..1, default 1 | help "Master Opacity: fade all output to black" |
| Master bypass | makes all output black | help "Master Bypass" |
| Clear all layers | ejects every clip | help "Clear All Layers" |
| Master speed | default 1 | Example.avc composition `Speed default="1"`; range 0..2 **estimated** |

## Layers
- Layer 1 is the bottom of the stack; higher layers are mixed on top (layerIndex order in Example.avc).
- One connected clip per layer; triggering another clip in the same layer replaces it.
- Bypass = layer invisible; Solo = only this layer shows (help `soloLayerButton`, `bypassLayerButton`).
- Clear (X) = eject the playing clip (help `clearLayerButton`).
- Video opacity slider 0..1, default 1 (Example.avc `Opacity default="1"`); it is the `opacity`
  uniform fed into the layer's blend mixer.
- Crossfader group: none / Bus A / Bus B (REST `Layer.crossfadergroup`, strings "Bus A","Bus B").
- Layer transition: duration 0..10 s (help "Transition Time … between 0-10 sec"), default 0 **estimated**;
  transition mixer = Alpha in transition mode (`mix(A,B,t)`).
- Default layer blend: Add (Example.avc layer blend id 67464114 differs from crossfader's 67464115;
  mapping inferred, see unknown unk_bf30e25782dc94e5).

## Blend modes (mixer shader library embedded as strings in the binary, `mixers`/`blending` includes)
All colours are premultiplied. `A` = what is below, `B` = the layer, `o` = layer opacity.
- `psAlpha(a,b) = a + (1-a)·b`
- `psMixer(A,B,blend,amt)`: r = mix(A, blend, B.a); r = mix(B, r, A.a); return mix(A, r, amt)
- `over(A,B) = A·(1-B.a) + B`
- **Alpha** (normal): B·o then over(A, B·o). In transition mode: mix(A,B,o).
- **Add, Subtract, Multiply, Screen, Overlay, Darken, Lighten, Difference, Burn, Dodge, Exclusion, HardLight**:
  pre = min(1, 2o); post = max(0, 2(o-0.5));
  blend = vec4(f(unpremul A, unpremul B)·psAlpha, psAlpha);
  result = mix(psMixer(A,B,blend,pre), over(A,B), post).
  So the blend effect is full at 50% and turns into a plain "over" at 100%.
- f functions: Add = min(A+B,1); Subtract = max(A-B,0); Multiply = A·B; Screen = 1-(1-A)(1-B);
  Darken = min; Lighten = max; Difference = |A-B|; Exclusion = clamp(0.5-2(A-0.5)(B-0.5),0,1);
  Burn = clamp(1-(1-A)/max(B,1e-5),0,1); Dodge = min(A/max(1-B,1e-5),1);
  Overlay: A>0.5 ? 1-(1-2(A-0.5))(1-B) : 2AB; HardLight = Overlay with A and B swapped.
- **Cut**: o > 0.5 ? B : A.
- Mixer list seen in code: Add, Add50, Alpha, BlackAndWhite, Burn, Burn50, Cut, Darken, Difference,
  Difference50, DifferenceI, Dissolve, Distance50, Dodge, Dodge50, Exclusion, HardLight, Lighten,
  Lighten50, LumaKey, LumaKeyI, Mask50, Multiply, Multiply50, Overlay, Overlay50, Screen, Subtract,
  Subtract50, MixToBlack, MixToColor, MixToWhite (function 0x100f5f8fc and mixer source paths).

## Crossfader (constructor 0x100e2a0ac)
| Value | Number / rule | Source |
|---|---|---|
| Phase range | -1 (side A) .. +1 (side B) | doubles at 0x10236be00 (-1.0, 1.0) loaded for "Phase" in 0x100e2a0ac |
| Phase default | 0 (middle) | `str xzr` default passed with "Phase" in 0x100e2a0ac |
| Behaviour choices | Cut, Cut & Return, Jump, Fade (Legacy); default Cut | inline strings + `stack_e0 = 0` before "Behaviour" in 0x100e2a0ac |
| Curve choices | Linear, Gentle, Fast, Cut; default Linear | inline strings + default 0 before "Curve" in 0x100e2a0ac |
| Curve objects | Linear → LinearCurve; Gentle → SineCurve(1.0); Fast → SineCurve(2.0); Cut → CutCurve | RTTI `11LinearCurve`, `9SineCurve`, `8CutCurve`; doubles 1.0/2.0 stored at +0x20 (0x100e2ab58, 0x100e2ac5c) |
| LinearCurve | p = 0.5x + 0.5; gainA = 1 − p, gainB = p | function 0x100e2dd60 |
| SineCurve(k) | p = 0.5x + 0.5; lo = 0.5 − 0.5/k; hi = 1 − lo; p < lo → A=1, p > hi → A=0; else A = (sin(π·(p−lo)/(hi−lo) + π/2) + 1)/2; B = 1 − A | function 0x100e2dc90 (vtable 0x10348b830) |
| CutCurve | x < 0 → A=1, B=0; else A=0, B=1 | function 0x100e2dd48 |
| Gains applied | bus A layers × gainA, bus B layers × gainB, unassigned × 1 | **estimated** (how the gains reach the layers isn't traced) |
| Cut & Return | jump to the side while the button is held, go back on release | **estimated** from the name |
| Jump | pressing the side you're on jumps to the other side | **estimated** from the name |
| Fade (Legacy) | glide to the side over 4 beats | manual, Composition > Crossfader |

## Tempo (TempoController, function 0x100fc5064)
| Value | Number | Source |
|---|---|---|
| Tempo default | 120 BPM | constant 0x405e000000000000 in 0x100fc5064 |
| Tempo min / max | 20 / 500 BPM | doubles at 0x102386000 (20.0, 500.0) read in 0x100fc5064 |
| Example tempo | 128 BPM | Example.avc TempoController value |
| Controls | Tap, Resync, Pause, /2, ×2, Pull/Push (nudge), Metronome | strings in 0x100fc5064 + help |
| Tap | ≥2 taps sets BPM, 4+ more accurate | help `bpmTapButton` |
| Tap average | mean of the last intervals, up to 8 **estimated**; reset after 2 s gap **estimated** |
| Resync | beat clock back to bar 1 beat 1 | help `bpmResyncButton` |
| Beats per bar | 4 **estimated** (CurrentBar/CurrentBeat params exist) |
| Nudge (Pull/Push) | while held, BPM × (1 ± range/100) | help "Tempo Nudge Value: the percentage that the BPM will shift up or down while holding down the nudge buttons" |
| Tempo Nudge Range | default 10 %, range 0–50 % | preferences panel 0x1011c94c4: `fmov d0, #10.0` at 0x1011cada4, range pair {0.0, 50.0} at 0x1023a2550 |
| Tempo driver | class MainTempoDriver, vtable 0x103499da8, ctor 0x100f78a2c stores the 120 BPM default at +0x540 | 0x100f78a2c |

## Clips
- Clips here are procedural generators (placeholders for Arena's video files and generators).
- Column trigger launches every clip in that column (help "Column Trigger").
- Clip speed default 1 (Example.avc clip `Speed default="1"`), range 0..4 **estimated**.

## Preferences (preferences panel built in 0x1011c94c4)
Strings found there: Default Layer Blend Mode, Default Video/Audio Clip Transport, Default Video/Audio Clip Play Mode,
Primary Color, Primary Hover Color, Desired Size, Tempo Nudge Range. The rebuild offers Default Layer Blend Mode,
default transition, default clip speed, Tempo Nudge Range, Primary / Primary Hover colour, Dark Transparency Grid
(help text), render size and interface size. Primary colour default #3DA5E0 and hover #6CC0F0 are **estimated**.

## Advanced Output (help text in docs/help/English.xml)
- Screens have a width, height and opacity; each holds slices; screens and slices can be enabled/disabled.
- Slice Input Selection: the part of the composition the slice shows (left, top, width, height in composition pixels).
- Slice Output Transformation: where it lands on the screen; this rebuild uses four draggable corner points (perspective warp).
- Soft Edge: per-side blend width; curve from the soft-edge shader string in the binary:
  c < 0.5 → lum·(2c)^power, else 1 − (1−lum)·(2(1−c))^power, then c^(1/gamma).
  Defaults power 2.0, luminance 0.5, gamma 2.2 (comments `// default` in that shader).
- New screen = 1280 × 720 with one full-size slice **estimated** (matches composition size).
- Each screen can be shown in its own window for a projector; double-click or F toggles full screen.

## Effects (parameter names and defaults from default/Presets/Video Effects/*.xml `default=` values)
Invert RGB (R 1, G 1, B 1), Flip (Horizontal 1, Vertical 0), Mirror (Flip X 0, Flip Y 0), Colorize (Hue 0, Saturation 1,
Brightness 1), Kaleidoscope (Angles 0.3), Tile (Tile X 0.1, Tile Y 0.1), Shift RGB (Distance 1, R/G/B 0),
LoRez (Pixel Size 0, Bit Reduction 0), Vignette (Roundness 0.3, Size 0, Softness 0.96).
How each parameter maps to the picture is **estimated** (Arena's effect shaders weren't read one by one).
Effects can sit on a clip, a layer or the composition, applied top to bottom.

## Clips
| Value | Number / rule | Source |
|---|---|---|
| Cue points per clip | 6 | help "Use these six cue points to jump to different positions in the clip" |
| Clip Trigger Style | ids 0 Composition Determined (layer) / Layer Determined (clip), 1 Normal, 2 Piano, 3 Toggle; layer default Composition Determined | function 0x100743230 (choices built inline, default value 0) |
| Trigger resolution | clip → layer → composition when "Determined" | names in 0x100743230 and strings "Layer Determined", "Composition Determined" |
| Beat Snap | ids 0 Composition Determined, 1 None, 2 8 Bars, 3 4 Bars, 4 2 Bars, 5 1 Bar, 6 1/2 Bar, 7 1/4 Bar | function 0x100741f00 |
| Beat Snap default | None (id 1) for compositions; default/Example.avc stores 5 (1 Bar); clips default Composition Determined | Example.avc `ParamChoice name="Beat Snap" default="1" value="5"` |
| Play Mode | Loop, Bounce, Random, Play Once & Clear, Play Once & Hold; default Loop | function 0x1006ab448 (preferences DefaultVideoClipPlayMode) |
| Play Mode Away | Restart, Continue, Relative; default Restart | function 0x1006ab448 (DefaultVideoClipPlayModeAway) |
| Play Mode Away rules | Restart = from the in point; Continue = from where it was stopped; Relative = as if it kept playing | **estimated** from the names |
| Transport | Timeline or BPM Sync (clip lasts N beats) | REST note "Only Timeline and BPM Sync transport types are supported"; DefaultVideoClipTransportType in 0x1006ab448 |
| Auto Size | Fit, Fill, Stretch | help "Auto Size … fit, fill or stretch" |
| Generator timeline length | 10 s | **estimated** |
| Video files | DXV straight from the file; H.264 / HEVC / ProRes and others through ffmpeg | codec check `kMDItemCodecs = DXD3` on Arena's media |
| Parameter animation | Sine, Saw, Square, Random over 0.5–16 beats | Arena animates parameters with BPM; shapes **estimated** |

## Autopilot (function 0x1006d3668)
| Value | Number / rule | Source |
|---|---|---|
| Layer target | Off, Play Previous Clip, Play Next Clip, Play Random Clip | strings "Play Previous ", "Play Next ", "Play Random " + "Clip" in 0x1006d3668 |
| Composition target | Off, Play Previous Column, Play Next Column, Play Random Column | same function, "Column" suffix |
| Skip Empty | on by default | `w8 = 1` before "Skip Empty" in 0x1006d3668 |
| Loops before moving on | 1 | `w8 = 1` before "Loop" spinner in 0x1006d3668 |
| Composition duration source | Clip Transport, Beats, Seconds, Shortest Clip, Longest Clip, Top Clip, Bottom Clip | inline choice strings in 0x1006d3668; the rebuild offers all but Clip Transport |
| Beats / Seconds amount default | 16 | **estimated** |
| Skip Empty off | an empty slot stops the layer | **estimated** from the name |

## Shortcuts (default/Shortcuts/*.xml)
- A shortcut ties a source (key or MIDI message) to a target path, like Arena's `/composition/layers/N/clips/N/connect`,
  `/composition/columns/N/connect`, `/composition/layers/N/master`, `/composition/layers/N/bypassed`, `/composition/master`,
  `/composition/bypassed` (paths in the APC MINI MK II preset).
- Arena's RawInputMessage key ends in the MIDI status and data bytes (e.g. `…0d90` = note-on ch 1, note 13).
- APC mini mk2 layout decoded from that preset: clip pad note = (clip−1)·8 + (layer−1); layer bypass note 100+layer−1;
  column note 120−column; composition bypass note 122; layer fader CC 48+layer−1; master fader CC 56; all channel 1.
- Layer Master is its own fader, separate from Video Opacity: "Adjust the opacity and volume of the layer in one fell swoop"
  (help `masterSlider`). Output opacity = opacity × master × crossfader gain; volume = volume × master. The APC faders drive it.
- Shortcut records (writer 0x1010db294, reader 0x1010dc940): Shortcut{name, uniqueId, paramNodeName, behaviour},
  ShortcutPath{name, path, translationType, allowedTranslationTypes}, RawInputMessage{key, value, numSteps}.
- behaviour per target in the APC preset: 1028 clip/column connect (event), 4 bypassed (toggle), 8 master (range).
- Translation types (string table at 0x103026505): Velocity, 14-Bit, CC Fine, Absolute, Button, Relative, Fake relative.
  The APC preset uses translationType 1 (Velocity) everywhere with numSteps 128: value = data byte / 127.
- Note-on (velocity > 0) presses, note-off / velocity 0 releases (so Piano clips work). For CC on a button, ≥ 64 presses — **estimated**.
- Learn prompts are Arena's own: "Press a key on your keyboard." (0x103026411) and
  "Press MIDI note or dial MIDI controller." (0x10302642f).
- Pad lights: each clip pad gets its state back as a note-on velocity = NamedValue × 127 (APC preset NamedValues
  Empty 0, Disconnected 0.25, Previewing 0.5, Connected 0.75, Connected & previewing 1). "Previewing" = the selected clip.
  Bypass/solo/column lights on = 127, off = 0 — **estimated**. Sent every 100 ms, only when a value changes.
- Composition Settings has Size, FrameRate and Color Depth (8bpc / 16bpc) (labels in 0x10111b5d8); the default frame rate
  wasn't found, so recording stays at 30 fps (**estimated**).

## Recording (default/Presets/Render and Record)
- Presets "H264 Low/Medium/High Quality" (Codec H264, AutoSize Fit, AudioEnabled 1, 44100 Hz) and output folder
  "Documents/Resolume Arena/Recorded". The rebuild records H.264 MP4 at 30 fps to Documents/ArenaMixer/Recorded;
  bit rates 4 / 10 / 24 Mbit/s **estimated**; audio is not recorded yet.

## Dashboard (default/Example.avc <Params name="Dashboard">)
- 8 links (Link 1..8); the example names them RGB, Hue, Distort, Flip, Kaleido, Mirror, Twitch, Trails, all at 0.
- An effect parameter linked to a dashboard knob follows min + (max−min)·knob.

## Composition size and layer transform
- Composition size editable (Arena's Composition Settings width/height); example 1280 × 720.
- Layer transform (position, scale, rotation) applies after the layer's effects; ranges **estimated**.

## Look (reference/picture-1.jpg, a screenshot of Resolume Arena 7.28.1)
Colours sampled from the screenshot: accent mint #81fed2 (active column, selected layer name, active deck, play),
buttons/name bars #3a3a3a, panels #2c2c2c, empty grid #0f0f0f, empty slots #191816, value boxes and slider tracks #161513,
layer audio fader #905372, video fader #49917a, open effect headers #295244. Layout: menu/title bar; clip grid with a
350 px layer strip (big ✕, B, S, blend dropdown, M/A/V faders, name bar with A/B bus); column headers with ▶/■ triggers;
crossfader + deck tabs row; BPM toolbar; four panes (monitors, Composition/Layer, Clip, Files/Compositions/Effects/Sources/Record)
with a Help box; status bar with the clock. Parameter rows: right-aligned label, value box, − +, bar.

## From the Resolume manual (resolume.com/support/en/…, read 2026-11-06)
- layers: "Grab the 'V' slider to fade the layer in and out … the 'A' slider to fade the audio … the 'M' slider to control both".
  Default blend mode is Add. Transition time 0–10 s, default transition blend Alpha. X ejects, B bypasses, S solos.
- layers: Mask Layer modes Disabled / All Below (= Mask50) / One Below (luma track matte); "Alpha will be treated as black";
  thumbnails shown in greyscale. Ignore Column Trigger, Fader Start (restart when faded up), Lock Content (no eject or other
  clip), '#' in a layer name shows its position. New layer: ⌘L, added on top.
- clips: Normal retriggers restart; Toggle turns off on second trigger; Piano plays while held. Beat Snap "Composition
  determined" uses the composition's setting. Clip Column Trigger can override the layer's Ignore.
- autopilot: Random has Other (default, never retriggers the current one), Any and Bag (each once, then reshuffle).
  Layer default duration is Clip Transport. Group/composition looping on by default; off repeats the last column.
  Clip actions: Layer Determined (default), Do Nothing, previous/next/random/first/last. Loops = repeats before moving on.
- bpm: Tap a few times; Resync jumps to "the first beat of the first bar of the first phrase"; 4 beats a bar, 8 bars a
  phrase; the indicator outlines every 16 beats; + / − change the BPM slightly; Nudge Up/Down only while held.
- recording: default folder Documents/Resolume Arena/Recorded; After Recording can place the movie onto an empty clip
  (help: "the recorded clip is added to the deck"); default preset DXV3 normal quality with WAV audio. The rebuild records
  H.264 without audio (DXV can't be written here).
- midi-shortcuts: any button can be Piano (momentary) with Invert; CC buttons need Mode = Button. Not built: per-shortcut
  Range/Value/Piano options.
Still not stated anywhere read: tap-averaging count and reset time, nudge percentage, + / − step size.

## Beat clock (MainTempoDriver, 0x100f78c64)
- Beat position advances by elapsed milliseconds ÷ (60000 ÷ BPM) — the constant 60000.0 (0x40ed4c0000000000) is used
  in every branch. The rebuild uses the same: beat += dt · BPM / 60.
- The toolbar (ToolbarTempoComponent, built in 0x1012070fc) has playButton, stopButton, bpmDecButton, bpmIncButton,
  bpmPullButton, bpmPushButton, bpmTapButton, bpmResyncButton, bpmDivideButton, bpmMultiplyButton, metronomeButton and a
  LINK toggle (inline names in that function); its buttons send TempoPull / TempoPush / TempoTap / Resync events to the
  TempoController (0x100fc5064). The −/+ (Dec/Inc) step and the tap averaging live behind those events and weren't
  readable here: 1 BPM per click and "mean of the last 8 taps, reset after 2 s" stay **estimated**.
- Mask Layer choice names ("All Below", "One Below") aren't stored as plain strings in this build; the layer has a
  `maskmode` parameter (REST name list at the layer params). The three modes come from the manual.

## App folders and bundle (installer round)
- User folder (0x100679e7c): special location 1 (Documents) + product folder "Resolume Arena" (bytes at 0x10225ced8);
  subfolders Compositions (0x10067bce4), Recorded (0x10067640c), Preferences (0x10067b6b4). Application Support uses
  special location 9 + the same product folder (0x10067a094). The rebuild uses ~/Documents/Arena Mixer/{Compositions,
  Recorded, Preferences} and moves files from the old ArenaMixer folders on first start.
- Arena's Info.plist: NSAppSleepDisabled true, CGDisableCoalescedUpdates true, NSHighResolutionCapable true, document
  types .avc (compositions) and .cwired (Wire), camera and microphone usage texts. The installer's app now carries the
  first three; it doesn't register a document type (compositions are saved as .json).

## Version 0.3.0: built from the Resolume manual (PDF, Avenue & Arena 6/7 era)
Everything below follows the manual's text; where the manual gives no number or formula the behaviour is our own
and marked **estimated** in the code comments.
- **Clips**: name bar selects without triggering; Clip Target Own / Active / Free Layer; persistent clips; Paste Effects;
  thumbnails; snapshot; RGB/A toggles, size, clip blend mode, alpha type; audio clips, audio sharing a slot, pan;
  Auto Pilot to a specific clip; BeatLoopr; image sequences.
- **Layers**: drag to reorder, duplicate, insert, Clear Clips, random transition, size and Auto Size, first clip on load,
  transport strip. 35 blend modes: the binary's mixer list plus the manual's transition blends; the formulas of
  B&W, Dissolve, Difference I, 50 Distance, Luma Key (I), to Black / White, Shift RGB, Twitch, Cube and MultiTask are **estimated**.
  "50" blends reach their full mix at 100 % opacity (manual). MixToColor is not built.
- **Composition**: description, frame-rate cap, 8 / 16 bpc; master speed leaves BPM-synced clips alone; crossfader
  buses are mixed first and placed at the lowest bussed layer, with a crossfader blend mode; Fade (Legacy) = 4 beats.
- **Groups**: own blank canvas, default Alpha at 100 %, own column trigger, eject, bypass, solo, speed, effects,
  transform, bus, Ignore Column Trigger and Lock; never empty; no nesting.
- **Effects**: 41 video effects and 6 audio effects; names from Arena's lists, parameters and pictures **estimated**
  except the nine recorded above. Presets, default preset, blend mode per effect, effect clips, Trails feedback.
- **Parameter animation**: Timeline, BPM Sync, Clip Position, Audio Analysis (low / mid / high / all with gain and
  fall), Dashboard; envelopes with keyframes, easing and curves; dashboards on composition, group, layer and clip.
  Animated values are applied per frame and never saved.
- **Output**: display picker, Identify Displays, FPS / Test Card / Display Info, snapshot; slices with flip, rotate,
  polygon / mask, routing from layer, group, preview or screen; perspective, linear grid and bezier grid warping
  (bezier = smooth curve through the grid points, **estimated**); output masks; black level compensation
  ((c + black·(1 − c))·gain, **estimated**); virtual screens; presets; undo.
- **DMX output**: Lumiverse screens, fixtures with channel distribution, colour space and gamma; Art-Net at 40 Hz.
- **Control**: shortcut options (Toggle / Value / Velocity / Mouse, Piano, Invert, Range; CC Absolute / Button /
  Relative / Fake Relative; Target by position / this / selected; Shortcut Groups), presets as files; OSC in and out
  on Arena's addresses; Art-Net DMX input; MIDI Clock; SMPTE LTC with a clip transport.
- **Not built**: Syphon / Spout, NDI, Ableton Link, Denon player sync, registration, DXV export plugins, Wire,
  Input/Output guide images, audio device choice, MixToColor.

## Import of Resolume files (src/rules/resolume.rs, read from files saved by Arena 6.1.5 and 7)
- **Advanced Output preset (.xml)**: `XmlState/ScreenSetup/screens/Screen/layers/Slice`. InputRect = four points in the
  pixels of `CurrentCompositionTextureSize` (scaled when this composition has another size). Output = `Warper`:
  a `BezierWarper` grid (controlWidth × controlHeight vertices) followed by a `Homography` (src quad → dst quad).
  A flat grid becomes a four-corner slice at the homography's corners; a bent grid becomes a Linear / Bezier warp
  grid with every point passed through the homography. Screen size comes from the output device.
  Not imported: polygons, masks, slice contrast / colour, "Is Key", soft edge widths, non-composition inputs.
- **Composition (.avc)**: size, tempo, decks (the master fader is always set to 100 %), columns, layers (master, opacity, blend, transform
  position, size), clips (file, name, in / out, speed, direction, play modes, pixel size, RGBA toggles, blend,
  opacity, transform scale / position), text generators, effects that exist here. Arena saves only changed
  parameters; Colorize takes Hue; Brightness & Contrast: Brightness as stored, Contrast = 1 + stored; Levels: Base = 2v - 1, Midpoint = 4v^2 (estimated), Ratio = 2v. An effect's bypass is read from its DryWetEffect wrapper.
  Not imported: Syphon sources, other generators (placeholder), clip Auto Pilot (stored as base64 pairs), shortcuts.
- Clips are drawn at their own pixel size like in Arena (`video.width/height`), so a 1920 × 1080 clip in a layer
  moved by ±960, ±540 lands in one quarter of a 3840 × 2160 composition.

## Preview and output
- Clicking a clip's **name** selects it and shows it in the Preview Monitor without triggering it (manual, Clips >
  Trigger Settings: "You can select a clip, rather than trigger it, by clicking the name handle"). Clicking a layer's
  name, a group's name or the Composition button previews that (help texts "Preview Layer", "Previews the composition").
- Clicking a clip's **picture** triggers it into the output. The Clip panel shows it, the Preview Monitor stays on
  what was being previewed (Arena reports "Connected" and "Previewing" as separate states of a clip).
- **X** on a layer ejects its clip from the output; X on the composition strip ejects all layers.
- The Composition Monitor, recordings and output snapshots start every frame from black, the Preview Monitor and
  thumbnails from empty: with nothing playing, a layer bypassed or the composition bypassed (blackout) they show
  black instead of the last picture.

## Text: Text Animator, Text Block and the Text Block effect (src/rules/text.rs, src/words.rs)
Sources read: the program's strings (Text Animator description at 0x10302eceb: "animation of characters, lines, words or the entire text block"; Text Block description at 0x103029bce; default font "Arial" at 0x103029a92 next to "Alignment" and "AlignmentVertically" 0x103029aa2; the per-element names "Animated Position X/Y", "Animated Outline Width", "Animated Glow In/Out" at 0x10302ed88–0x10302edd8; "Spacing Y", "Font", "Style", "Outline Width", "Glow In", "Glow Out" in the parameter-name table), Arena's own Text Animator presets (Documents/Resolume Arena/Presets/Sources/Text Animator/*.xml: Type On & Off, Flickr, One Shot, Wave, Dangle, Countdown from 10) and Example.avc (TextGenerator and TextEffect).
- Three kinds: Text Animator (TextGenerator), Text Block (BlockTextGenerator, a still block for labels) and the Text Block effect (TextEffect: "overlays text on top of your content as an effect").
- Text Animator parameters, in Arena's order: Text, Font, Style, Color, Size, Alignment, Position X, Position Y, Spacing X, Spacing Y, Animated, Range, Order, Delay, then the element parameters Opacity, Scale, Animated Position X, Animated Position Y, Rotation, Anchor X, Anchor Y.
- Ranges and defaults (from the presets' ValueRange): Size 0.5–10, default 1; Position X/Y, Animated Position X/Y and Anchor X/Y −16384–16384 px, default 0; Spacing X/Y −20–200, default 0; Delay 0–2000 ms, default 100; Opacity 0–1, default 1; Scale 0–10, default 1; Rotation −π–π, default 0; Animated off; Range 0; Order 0.
- The animation rule: the text is cut into elements by Range (0 characters, 1 lines, 2 words, 3 the whole text — in the order the description names them). Every element has its own copy of the element parameters. Their animations (timeline or BPM) run per element; with Animated on, element number n in the chosen Order runs Delay × n ms behind the first. That is how "Type On & Off" works: Opacity jumps from 0 to 1 at 0.528 of its envelope, ping-pong, and each character is 100 ms behind the one before, so the word types on and off. Animations driven by audio, a dashboard dial or the clip position act on the whole text at once.
- Text presets — rebuilt value for value from Arena's preset files (Presets/Sources/Text Animator/*.xml). Timing rule: an animation lasts 5 s (defaultDuration) × DurationSource scale ÷ Speed. PlayDirection 0 = backward, 1 = paused (the default of a still parameter), 2 = forward — Countdown from 10 is stored at phase 1 with Anchor Y −14400 = the envelope's last value 0.0605 of −16384…16384, which only fits forward. PlayMode 0 loop, 1 ping pong, 2 random, 3 play once. All presets use Arial Black, Regular.
  - Type On & Off: Animated, Range characters, Delay 100 ms; Opacity 0→1 stepping at 0.5278–0.5288 of 5 ÷ 1.8195 = 2.748 s, forward, loop.
  - Flickr (here "Flicker"): Delay 108.65 ms; Opacity random, a new value every Interval 0.0508 × 5 ÷ 0.5904 s; resting Opacity 0.779.
  - One Shot: Range lines, Size 1.576; played once backward: Opacity 1→0 in 5 ÷ 4.221 s, Scale 3.33→0 in 5 × 0.333 ÷ 4.246 s, Rotation 0→−0.356 rad in 5 × 0.0567 ÷ 1.501 s.
  - Wave / Dangle: Rotation −0.3576…0.2821 rad, eased (Arena curve 4, here ease in-out), 5 × 0.1018 ÷ 0.8777 = 0.58 s, ping pong; Anchor Y −219.2 (Wave) / +272.0 (Dangle).
  - Countdown from 10: lines 10…0 as one block (Range all), Size 8.86, Alignment 1, Delay 4; Animated Position Y 7950 brings the first line to the middle; Anchor Y over 10 s (Speed 0.5), once: hold 0.07, slide 0.03, nine equal steps. One step here is one line of our layout (Arena's step is 1600 units; its line pitch isn't known to us).
  - Countdown from 10 with fade: the Text itself is animated over its 10 lines in 10 s, once, forward; Opacity per second holds 1 for 0.05, falls to 0 by 0.09 (Arena curve 10, here ease-in), back to 1 at 0.101; Size 10, Alignment 1, Position Y −51.76, Range words.
- Directions: Position Y and Animated Position Y move down when positive (Countdown's +7950 brings the top line to the middle); Anchor Y points up (Dangle hangs from +272, Wave sways on −219); the element turns around its anchor and moves by −anchor.
- Colours in Arena files are one number with red in the lowest byte (0xAABBGGRR): Example.avc's 4291795070 has Red 0.494 = 0x7E (low byte), Green 0.596 = 0x98, Blue 0.812 = 0xCE. White is 4294967295.
- Text Block effect defaults (Example.avc TextEffect): Text, Font Arial, Style Bold, Color white, Size 1.
- Decompiled, function 0x1010d6620 (text settings fixer, called from 0x1010d6510 while a file loads; it acts on render passes of type TextBlock, TextEffect, BlockTextGenerator and TextG…): if Spacing Y is not 0 it becomes −100 when below −144, otherwise min(Spacing Y, 200) × 0.65625; a missing Position Y is created as 0 and a missing Size as 1; then Position Y += (new Spacing Y ÷ −100) × 72 × Size. So the text unit is 72 px × Size and Spacing is a percentage of it — we use 72 px per Size and Spacing X / Y as percent of the font size.
- Decompiled, function 0x1010d8194 (called from 0x10108cfd8, which then reads versionInfo, and from 0x101095b9c), same render pass types: new Outline Width = old × 0.53125; Glow In and Glow Out (when above 0) = 0.53125 × glow × ((1 − old Outline Width) + 0.53125 × new Outline Width). Font and Style are looked up by name in the same pass.
- Decompiled, function 0x1010c70e8 (createTextParam): an old plain Param named Text becomes a text parameter ("Empty Name" / "Not a Param element" are its errors).
- We run both fixers on files whose versionInfo majorVersion is below 7 (which versions Arena runs them for is estimated).
- Estimated (not found in the program): the labels of Alignment (Center, Left, Right), the Text Block vertical alignment (Middle, Top, Bottom) and Order (Forward, Backward, Random); how Outline Width, Glow In and Glow Out are drawn (outline = 0.25 × font size at 1, glow out = blur of 0.5 × font size at 1); Text Block wraps lines at 90 % of the frame width and keeps a 5 % margin.
- Our default text is "Arena Mixer" (Arena's is its own product name).

## Effects, second look (src/rules/constants.rs EFFECTS, src/engine/shaders.json)
Each Arena effect's code in the program is a block of shaders followed by its source path …/effectlibrary/effects/RA<Name>.cpp and then its parameter names and description. Defaults and ranges come from Documents/Resolume Arena/Presets/Video Effects/*.xml and Example.avc. The formulas below are restated; the shader code is our own.
- Add Subtract (RAAddSubtract): R, G, B from −1 to 1, default 0; the colour gets each value added, kept between 0 and the pixel's alpha.
- Brightness & Contrast (RABrightnessContrast): on the un-premultiplied colour, brightness is added first and the result multiplied by contrast (not around mid-grey); defaults brightness 0, contrast 1 (estimated slider ranges −1–1 and 0–2).
- Blur (RABlur): parameters Blur, Blur X Distance, Blur Y Distance, Quality, Gaussian; samples are spread along the X/Y distance. Our kernel is a 9×9 Gaussian scaled by Blur and the two distances (Quality and Gaussian are not built).
- Colorize (RAColorize): luminance from weights 0.3588, 0.4020, 0.2392 when Weighted (default on) or HSL lightness otherwise, optionally inverted, then black → the effect colour by that luminance. Defaults: colour red (4278190335), Contrast 0.2, Greys tolerance 0.3. How Contrast bends the luminance is estimated; Palette mode and Keep Greys are not built.
- Hue Rotate (RAHueRotate): in HSL, hue × Hue Scale + Hue Rotate (wrapped), saturation × Sat. Scale. Default Hue Rotate 0 (Example.avc).
- Invert RGB (RAInvertRGB): each channel becomes |value − colour|, R, G, B default 1 — in-between values give partial inversions.
- Kaleidoscope (RAKaleidoscope): segments = floor(Angles × 12); the angle around the centre, minus Rotation × 2π, is folded into one segment and mirrored at its middle, Input Rotation × 2π is added back, the distance is divided by Zoom. Defaults Angles 0.3; Zoom 1 and the rotations 0 are estimated.
- LoRez (RALoRezEffect): Pixel Size, Bit Reduction, Dither (all default 0). Cells take the colour at their centre; Dither shifts the colour by (Dither − 0.5) × Dither; Bit Reduction rounds the colour up to steps of its size and takes one step off. Pixel size → cell size (1 + 63 × value px) and Bit Reduction × 0.5 are estimated.
- Mirror (RAMirror): X, Y default 0, In / Out default 1, Flip X/Y default 0. Coordinates become |position − point| + point × In / Out, wrapped; at the default point 0 the picture is unchanged until X or Y is raised. Flip Y is not built (four settings).
- Strobe (RAStrobe): a solid colour laid over the picture by Opacity ("strobes a solid color over the content"); default white, Opacity 1. The flash rate on the beat is estimated.
- Tile (RATileEffect): Tile X/Y default 0.1, Skew X/Y default 0.5, Rotation Angle 0: rotate around the centre, multiply by the tile amount, skew, wrap. Tile count 1 + 10 × value is estimated; Skew Y is not built.
- Vignette (RAVignette): f = (1 − x²)(1 − y²) over the frame (−1…1), brightness = softness factor × (f ^ Roundness − Size), clamped. Defaults Roundness 0.3, Size 0, Softness 0.96 (presets). The softness slider → factor (20 at 0, 1 at 1) is estimated.
- Wave Warp (RAWaveWarp): Mode (sine, square, …), Height 0.2, Width 0.2, Angle 1 (Example.avc). The picture is pushed along the wave direction by Height × 0.5 with a frequency from 1 to 45 by Width. Other modes than sine and square are not built; the wave speed is estimated.
- Auto Mask (RAAutoMask): alpha = min(alpha, mask value × Contrast) where the mask value is a colour channel or luminance, optionally inverted. Luminance weights and Contrast default 1 are estimated.
- Bloom (RABloom): bright parts are picked with smoothstep(Threshold − Knee, Threshold, luminance), blurred, multiplied by Amount and added, alpha = min(alpha + glow alpha, 1). Defaults estimated.
- Distortion (RADistortion): the brightness of the pixel on the diagonal (y, y) shifts the row sideways by brightness × Distort × (Radius − 0.5) × 2, wrapped. Defaults Distort 0, Radius 0.55.
- Dot Screen (RADotScreen): a pattern sin(x) × sin(y) × 4 on rotated, scaled coordinates; the colour (mixed towards grey by Saturation) × 10 minus (5 + pattern). Angle/Scale/Saturation defaults are estimated.
- Exposure (RAExposure): colour × log2((Exposure + √2)²); Exposure 0 leaves the picture as it is.
- Fragment (RAFragment): Fragments 0.3, Distance 0.33, Rotation 0 (presets); how cells move is our own (estimated).
- Iterate (RAIterate): Iterations 0.3; Scale, RotateZ and OpacityChange default 0.5 = no change per copy (presets). Our copies: scale 2^((Scale − 0.5) × 2), rotation (RotateZ − 0.5) × π, opacity factor per copy (estimated); the other 18 Iterate settings are not built.
- Levels (RALevels): colour = Base + colour ^ Midpoint × Ratio; identity at Base 0, Midpoint 1, Ratio 1.
- PolarKaleido (RAPolarKaleido): Parts default 1 (Example.avc), Rings, Angle: polar coordinates (angle × Parts shifted by (Angle + 0.25) turns, radius × (Rings + 1)), wrapped, x flipped.
- Posterize (RAPosterize): colour = floor(colour ÷ Posterize) × Posterize when Posterize > 0; default 0.2 estimated.
- Ripple (RARipples): Frequency H, Amplitude H, Frequency V, Amplitude V (and Amplitude Both, not built); sine waves along each axis. Scales and speed estimated.
- Saturation (RASaturation): grey = colour · (0.30, 0.59, 0.11); above 1 the amount climbs as S^(S^S); result = (colour − grey) × amount + grey, kept within alpha.
- Threshold (RAThreshold): luminance against Threshold, softened by Smoothness with smoothstep(luminance − s, luminance + s, threshold); Color 1 above, Color 2 below (white and black here), alpha kept.
- Trails (RATrails): the last frame minus (1 − Feedback) per frame, the lighter of that and the new frame; Feedback default 0.9 (Example.avc).
- Twitch (RATwitchEffect): Global Twitch 1, every other setting 0 by default (so it does nothing until raised); Max Pos X/Y and Pos Frequency are built: at that rate the picture jumps by a random offset up to the maximum. Scale, Light, RGB, Opacity and Blur twitches are not built.
- Chroma Key (RAChromaKey with RAFilterAlphaBlur): keys on the hue distance to the key colour (HSV), with white/black thresholds and spill controls in Arena. Ours keys on hue distance weighted by saturation × value and greys the spill; thresholds are estimated.
- Text Block: see "Text" above.
- Still our own (names from Arena's list, behaviour estimated): Crop (Arena crops in pixels), Displace, Edge Detection, Goo, Mask (Arena's masks with an image), Point Grid, Radial Blur, Shift RGB, Solid Color, Stingy Sphere, Transform.

## Default keyboard shortcuts

Arena's "Default" keyboard preset is built in (`default_keys` in `src/rules/shortcuts.rs`) and added once to the
settings; keys the user had already assigned keep their assignment. A key source is `key:<code>` or
`key:Shift+<code>`. Shift + key acts on the composition (Shift+1–9 columns, Shift+←/→ previous / next column,
Shift+X disconnect all, Shift+B bypass, Shift+M master). A plain key acts on the selected layer (1/2/3 select a
layer, Q W E R T Y U I clips 1–8, ←/→ previous / next clip, X clear, B bypass, S solo, M master, A volume,
V opacity). P moves the selected clip (Position X and Y). Space tap, / resync, . tempo ×2, , tempo ÷2.
Keys on faders (M, A, V, Shift+M, P) use Mouse mode: hold the key and move the mouse. Shift+Cmd+←/→ switches
deck (fixed, not in the shortcut list). The earlier fixed keys (1–9 columns, arrows, Space, T, R) are gone.

## Clip size

A clip is drawn at its own pixel size (Resize: Original) until the clip's Resize or the layer's Auto Size says
otherwise, as in Arena (manual: "Original. This returns the clip to its original size"; Auto Size "Off will keep
the content as it is"). A 1920 x 1080 clip in a 3840 x 2160 composition therefore covers a quarter, centred, and
the layer's position moves it. Earlier versions fitted a new clip to the composition; clips saved by them keep Fit.
