//! Numbers and names from MECHANICS.md / mechanics.json (sources there). Keep them in sync.
pub const COMP_W: f64 = 1280.0; // default/Example.avc CompositionInfo
pub const COMP_H: f64 = 720.0;
pub const NUM_LAYERS: usize = 3; // Example.avc numLayers
pub const NUM_COLUMNS: usize = 9; // Example.avc numColumns

pub const TEMPO_DEFAULT: f64 = 120.0; // 0x100fc5064
pub const TEMPO_MIN: f64 = 20.0; // 0x102386000
pub const TEMPO_MAX: f64 = 500.0; // 0x102386008
pub const EXAMPLE_TEMPO: f64 = 128.0; // Example.avc TempoController
pub const TAP_MAX_INTERVALS: usize = 8; // estimated
pub const TAP_RESET_GAP: f64 = 2.0; // s, estimated
pub const BEATS_PER_BAR: f64 = 4.0; // estimated
pub const NUDGE_RANGE_DEFAULT: f64 = 10.0; // %, preferences spinner value 10.0, range 0..50 (0x1011cada4, data 0x1023a2550)
pub const MS_PER_MINUTE: f64 = 60000.0; // beat clock: beats = elapsed ms / (60000 / BPM) (0x100f78c64)

pub const XF_MIN: f64 = -1.0; // 0x10236be00
pub const XF_MAX: f64 = 1.0;
pub const XF_DEFAULT: f64 = 0.0; // 0x100e2a0ac
pub const XF_FADE_BEATS: f64 = 4.0; // manual: "Fade (Legacy) will do a slow fade to the clicked bus over 4 beats"
pub const XF_CURVES: &[&str] = &["Linear", "Gentle", "Fast", "Cut"]; // 0x100e2a0ac
pub const XF_BEHAVIOURS: &[&str] = &["Cut", "Cut & Return", "Jump", "Fade (Legacy)"]; // 0x100e2a0ac

pub const TRANSITION_MAX: f64 = 10.0; // s, help "between 0-10 sec"
pub const MASTER_SPEED_MAX: f64 = 2.0; // estimated
pub const CLIP_SPEED_MAX: f64 = 4.0; // estimated
pub const GEN_DURATION: f64 = 10.0; // s, length of a generator clip's timeline (estimated)
pub const CUE_POINTS: usize = 6; // help "these six cue points"

pub const SOFT_POWER: f64 = 2.0; // soft-edge shader comment default
pub const SOFT_LUMINANCE: f64 = 0.5;
pub const SOFT_GAMMA: f64 = 2.2;

// Blend modes (mixer library strings in the Arena binary). Index = shader mode number.
pub const BLENDS: &[&str] = &[
  "Add", "50 Add", "Alpha", "B&W", "Burn", "50 Burn", "Cube", "Cut", "Darken", "Difference", "50 Difference", "Difference I", "Dissolve", "50 Distance",
  "Dodge", "50 Dodge", "Exclusion", "Hard Light", "Lighten", "50 Lighten", "Luma Key", "Luma Key I", "50 Mask", "MultiTask", "Multiply", "50 Multiply",
  "Overlay", "50 Overlay", "Screen", "Shift RGB", "Subtract", "50 Subtract", "to Black", "to White", "Twitch",
];
pub const TRANSITION_BLENDS: &[&str] = &["Random", "Add", "50 Add", "Alpha", "B&W", "Burn", "50 Burn", "Cube", "Cut", "Darken", "Difference", "50 Difference", "Difference I", "Dissolve", "50 Distance",
  "Dodge", "50 Dodge", "Exclusion", "Hard Light", "Lighten", "50 Lighten", "Luma Key", "Luma Key I", "50 Mask", "MultiTask", "Multiply", "50 Multiply",
  "Overlay", "50 Overlay", "Screen", "Shift RGB", "Subtract", "50 Subtract", "to Black", "to White", "Twitch"]; // "there is also a random option, giving you a different transition every time"
pub const DEFAULT_LAYER_BLEND: &str = "Add"; // Example.avc layer blend (mapping inferred)
pub const DEFAULT_TRANSITION_BLEND: &str = "Alpha";

// Clip behaviour choices, read from the Arena binary (see MECHANICS.md):
// "Clip Trigger Style" choices built in 0x100743230 (ids 0..3).
pub const TRIGGER_STYLES: &[&str] = &["Normal", "Piano", "Toggle"];
pub const CLIP_TRIGGER_STYLES: &[&str] = &["Layer Determined", "Normal", "Piano", "Toggle"];
pub const LAYER_TRIGGER_STYLES: &[&str] = &["Composition Determined", "Normal", "Piano", "Toggle"];
// Play modes built in 0x1006ab448 (default Loop) and the "away" behaviour (default Restart).
pub const PLAY_MODES: &[&str] = &["Loop", "Bounce", "Random", "Play Once & Clear", "Play Once & Hold"];
pub const PLAY_MODES_AWAY: &[&str] = &["Restart", "Continue", "Relative"];
// "Beat Snap" choices built in 0x100741f00: id 0 Composition Determined, 1 None, 2..7 below. Values in beats.
pub const BEAT_SNAPS: &[(&str, f64)] = &[("None", 0.0), ("8 Bars", 32.0), ("4 Bars", 16.0), ("2 Bars", 8.0), ("1 Bar", 4.0), ("1/2 Bar", 2.0), ("1/4 Bar", 1.0)];
// Autopilot (0x1006d3668): Target Off / Play Previous / Play Next / Play Random, "Skip Empty" (on), loops 1.
pub const AUTOPILOT: &[&str] = &["Off", "Play Previous Clip", "Play Next Clip", "Play Random Clip"];
pub const COMP_AUTOPILOT: &[&str] = &["Off", "Play Previous Column", "Play Next Column", "Play Random Column"];
pub const AUTOPILOT_DURATION: &[&str] = &["Beats", "Seconds", "Shortest Clip", "Longest Clip", "Top Clip", "Bottom Clip"];
pub const AUTOPILOT_LOOPS_DEFAULT: f64 = 1.0;
// From the Resolume manual (support/en/autopilot, support/en/layers, support/en/clips):
pub const AUTOPILOT_RANDOM: &[&str] = &["Other", "Any", "Bag"]; // default Other: never retriggers the current one
pub const CLIP_AUTOPILOT_ACTIONS: &[&str] = &["Layer Determined", "Do Nothing", "Play Previous Clip", "Play Next Clip", "Play Random Clip", "Play First Clip", "Play Last Clip", "Play Specific Clip"];
pub const MASK_MODES: &[&str] = &["Disabled", "All Below", "One Below"]; // All Below = Mask50; One Below = luma track matte
pub const CLIP_COLUMN_TRIGGER: &[&str] = &["Layer Determined", "Ignore", "Trigger"];
pub const AFTER_RECORDING: &[&str] = &["Do Nothing", "Add to empty clip"]; // help 'recordButton': the recorded clip is added to the deck
pub const BPM_STEP: f64 = 1.0; // the − / + buttons next to the BPM (step size estimated)
pub const BEATS_PER_PHRASE: f64 = 32.0; // 8 bars of 4 beats (support/en/bpm); indicator outlines every 16 beats
pub const FIT_MODES: &[&str] = &["Fit", "Fill", "Stretch", "Original"]; // help "Auto Size: fit, fill or stretch"

pub const GENERATORS: &[&str] = &[
  "Plasma", "Rings", "Bars", "Sweep", "Checker", "Spinner", "Line Scape", "Static", "Strobe", "Tunnel", "Dots", "Waves", "Solid Color", "Gradient", "Lines", "Noise",
];

// Effects: [name, [param, default, min, max]...]. Names, defaults and formulas come from Arena's own effect
// presets (Documents/Resolume Arena/Presets/Video Effects), Example.avc and the RA<Effect>.cpp shader blocks in
// the program (see MECHANICS.md "Effects"). Where Arena keeps more than four settings, the first four are built.
/// One setting of an effect: name, default, lowest, highest.
pub type Param = (&'static str, f64, f64, f64);

pub const EFFECTS: &[(&str, &[Param])] = &[
    ("Add Subtract", &[("R", 0.0, -1.0, 1.0), ("G", 0.0, -1.0, 1.0), ("B", 0.0, -1.0, 1.0)]),
    ("Blur", &[("Blur", 0.3, 0.0, 1.0), ("Blur X Distance", 1.0, 0.0, 1.0), ("Blur Y Distance", 1.0, 0.0, 1.0)]),
    ("Brightness & Contrast", &[("Brightness", 0.0, -1.0, 1.0), ("Contrast", 1.0, 0.0, 2.0)]),
    ("Colorize", &[("Hue", 0.0, 0.0, 1.0), ("Contrast", 0.2, 0.0, 1.0), ("Weighted", 1.0, 0.0, 1.0), ("Invert", 0.0, 0.0, 1.0)]),
    ("Flip", &[("Horizontal", 1.0, 0.0, 1.0), ("Vertical", 0.0, 0.0, 1.0)]),
    ("Hue Rotate", &[("Hue Rotate", 0.0, 0.0, 1.0), ("Hue Scale", 1.0, 0.0, 2.0), ("Sat. Scale", 1.0, 0.0, 2.0)]),
    ("Invert RGB", &[("R", 1.0, 0.0, 1.0), ("G", 1.0, 0.0, 1.0), ("B", 1.0, 0.0, 1.0)]),
    ("Kaleidoscope", &[("Angles", 0.3, 0.0, 1.0), ("Rotation", 0.0, 0.0, 1.0), ("Zoom", 1.0, 0.0, 4.0), ("Input Rotation", 0.0, 0.0, 1.0)]),
    ("LoRez", &[("Pixel Size", 0.0, 0.0, 1.0), ("Bit Reduction", 0.0, 0.0, 1.0), ("Dither", 0.0, 0.0, 1.0)]),
    ("Mirror", &[("X", 0.0, 0.0, 1.0), ("Y", 0.0, 0.0, 1.0), ("In / Out", 1.0, 0.0, 1.0), ("Flip X", 0.0, 0.0, 1.0)]),
    ("Shift RGB", &[("Distance", 1.0, 0.0, 1.0), ("R", 0.0, -1.0, 1.0), ("G", 0.0, -1.0, 1.0), ("B", 0.0, -1.0, 1.0)]),
    ("Strobe", &[("Frequency", 0.5, 0.0, 1.0), ("Opacity", 1.0, 0.0, 1.0), ("Hue", 0.0, 0.0, 1.0), ("Saturation", 0.0, 0.0, 1.0)]),
    ("Tile", &[("Tile X", 0.1, 0.0, 1.0), ("Tile Y", 0.1, 0.0, 1.0), ("Skew X", 0.5, 0.0, 1.0), ("Rotation Angle", 0.0, 0.0, 1.0)]),
    ("Vignette", &[("Roundness", 0.3, 0.0, 1.0), ("Size", 0.0, 0.0, 1.0), ("Softness", 0.96, 0.0, 1.0)]),
    ("Wave Warp", &[("Height", 0.2, 0.0, 1.0), ("Width", 0.2, 0.0, 1.0), ("Angle", 1.0, 0.0, 1.0), ("Mode", 0.0, 0.0, 1.0)]),
    ("Auto Mask", &[("Contrast", 1.0, 0.0, 10.0), ("Invert", 0.0, 0.0, 1.0)]),
    ("Bloom", &[("Threshold", 0.5, 0.0, 1.0), ("Knee", 0.1, 0.0, 1.0), ("Amount", 0.5, 0.0, 2.0), ("Size", 0.4, 0.0, 1.0)]),
    ("Chroma Key", &[("Hue", 0.33, 0.0, 1.0), ("Threshold", 0.15, 0.0, 1.0), ("Softness", 0.1, 0.0, 1.0), ("Spill Threshold", 0.5, 0.0, 1.0)]),
    ("Crop", &[("Left", 0.0, 0.0, 1.0), ("Right", 0.0, 0.0, 1.0), ("Top", 0.0, 0.0, 1.0), ("Bottom", 0.0, 0.0, 1.0)]),
    ("Displace", &[("X factor", 0.3, -1.0, 1.0), ("Y factor", 0.0, -1.0, 1.0)]),
    ("Distortion", &[("Distort", 0.0, 0.0, 1.0), ("Radius", 0.55, 0.0, 1.0)]),
    ("Dot Screen", &[("Angle", 0.25, 0.0, 1.0), ("Scale", 0.5, 0.0, 1.0), ("Saturation", 1.0, 0.0, 1.0)]),
    ("Edge Detection", &[("Mult", 0.3, 0.0, 1.0)]),
    ("Exposure", &[("Exposure", 0.0, -1.0, 1.0)]),
    ("Fragment", &[("Fragments", 0.3, 0.0, 1.0), ("Distance", 0.33, 0.0, 1.0), ("Rotation", 0.0, 0.0, 1.0)]),
    ("Goo", &[("MaxDistortionX", 0.5, 0.0, 1.0), ("MaxDistortionY", 0.5, 0.0, 1.0), ("Speed", 0.3, 0.0, 1.0), ("Scale", 0.3, 0.0, 1.0)]),
    ("Iterate", &[("Iterations", 0.3, 0.0, 1.0), ("Scale", 0.5, 0.0, 1.0), ("RotateZ", 0.5, 0.0, 1.0), ("OpacityChange", 0.5, 0.0, 1.0)]),
    ("Levels", &[("Base", 0.0, -1.0, 1.0), ("Midpoint", 1.0, 0.0, 4.0), ("Ratio", 1.0, 0.0, 2.0)]),
    ("Mask", &[("Size", 0.4, 0.0, 1.0), ("Softness", 0.1, 0.0, 1.0), ("Square", 0.0, 0.0, 1.0)]),
    ("Point Grid", &[("Point Size", 0.3, 0.0, 1.0), ("Space", 0.6, 0.0, 1.0)]),
    ("PolarKaleido", &[("Parts", 1.0, 1.0, 12.0), ("Rings", 0.0, 0.0, 10.0), ("Angle", 0.0, 0.0, 1.0)]),
    ("Posterize", &[("Posterize", 0.2, 0.0, 1.0)]),
    ("Radial Blur", &[("Amount", 0.3, 0.0, 1.0), ("Center X", 0.5, 0.0, 1.0), ("Center Y", 0.5, 0.0, 1.0)]),
    ("Ripple", &[("Frequency H", 0.3, 0.0, 1.0), ("Amplitude H", 0.3, 0.0, 1.0), ("Frequency V", 0.3, 0.0, 1.0), ("Amplitude V", 0.0, 0.0, 1.0)]),
    ("Saturation", &[("Saturation", 1.0, 0.0, 2.0)]),
    ("Solid Color", &[("Hue", 0.0, 0.0, 1.0), ("Saturation", 1.0, 0.0, 1.0), ("Brightness", 1.0, 0.0, 1.0), ("Opacity", 0.5, 0.0, 1.0)]),
    ("Stingy Sphere", &[("Sphere size", 0.5, 0.0, 1.0)]),
    ("Text Block", &[("Size", 1.0, 0.5, 10.0), ("Position X", 0.0, -1920.0, 1920.0), ("Position Y", 0.0, -1080.0, 1080.0), ("Opacity", 1.0, 0.0, 1.0)]),
    ("Threshold", &[("Threshold", 0.5, 0.0, 1.0), ("Smoothness", 0.0, 0.0, 0.5)]),
    ("Trails", &[("Feedback", 0.9, 0.0, 1.0)]),
    ("Transform", &[("Scale", 0.5, 0.0, 1.0), ("Rotation", 0.5, 0.0, 1.0), ("Position X", 0.5, 0.0, 1.0), ("Position Y", 0.5, 0.0, 1.0)]),
    ("Twitch", &[("Global Twitch", 1.0, 0.0, 1.0), ("Max Pos X", 0.0, 0.0, 1.0), ("Max Pos Y", 0.0, 0.0, 1.0), ("Pos Frequency", 0.0, 0.0, 1.0)]),
    ("Slice Transform", &[("Slice", 0.0, 0.0, 1.0)]),
];
// Audio effects (Web Audio): [param, default, min, max]. Names from Arena's audio effect list; mapping is our own.
pub const AUDIO_EFFECTS: &[(&str, &[Param])] = &[
    ("Bitcrusher", &[("Bits", 0.5, 0.0, 1.0)]),
    ("Delay", &[("Time", 0.3, 0.0, 1.0), ("Feedback", 0.4, 0.0, 0.95), ("Mix", 0.4, 0.0, 1.0)]),
    ("Distortion", &[("Amount", 0.4, 0.0, 1.0)]),
    ("Filter", &[("Frequency", 0.6, 0.0, 1.0), ("Resonance", 0.2, 0.0, 1.0), ("High Pass", 0.0, 0.0, 1.0)]),
    ("Flanger", &[("Rate", 0.2, 0.0, 1.0), ("Depth", 0.5, 0.0, 1.0), ("Feedback", 0.5, 0.0, 0.95)]),
    ("Reverb", &[("Size", 0.5, 0.0, 1.0), ("Mix", 0.3, 0.0, 1.0)]),
];
// ---------- Text Animator / Text Block (MECHANICS.md "Text") ----------
// Parameter set and ranges from Arena's Text Animator presets (Presets/Sources/Text Animator/*.xml) and Example.avc.
pub const TEXT_FONT_DEFAULT: &str = "Arial"; // string next to the text code at 0x103029a92
pub const TEXT_FONTS: &[&str] = &["Arial", "Arial Black", "Helvetica Neue", "Futura", "Georgia", "Courier New", "Impact", "Menlo"];
pub const TEXT_STYLES: &[&str] = &["Regular", "Bold", "Italic", "Bold Italic"];
pub const TEXT_SIZE_DEFAULT: f64 = 1.0;
pub const TEXT_SIZE_MIN: f64 = 0.5;
pub const TEXT_SIZE_MAX: f64 = 10.0;
pub const TEXT_PX_PER_SIZE: f64 = 72.0; // Size 1 = 72 px (function 0x1010d6620 shifts Position Y by spacing / 100 x 72 x Size)
pub const TEXT_SPACING_MIN: f64 = -20.0;
pub const TEXT_SPACING_MAX: f64 = 200.0;
pub const TEXT_DELAY_DEFAULT: f64 = 100.0; // ms between one animated element and the next
pub const TEXT_DELAY_MAX: f64 = 2000.0;
pub const TEXT_SCALE_MAX: f64 = 10.0;
pub const TEXT_ALIGNS: &[&str] = &["Center", "Left", "Right"]; // estimated labels for choice 0, 1, 2
pub const TEXT_VALIGNS: &[&str] = &["Middle", "Top", "Bottom"]; // estimated labels (Text Block's AlignmentVertically)
pub const TEXT_RANGES: &[&str] = &["Characters", "Lines", "Words", "All"]; // in the order Arena's description names them
pub const TEXT_ORDERS: &[&str] = &["Forward", "Backward", "Random"]; // estimated labels
// Composition dashboard: 8 links (default/Example.avc <Params name="Dashboard"> Link 1..8, with these names there).
pub const DASHBOARD_SIZE: usize = 8;
pub const EXAMPLE_DASHBOARD: &[&str] = &["RGB", "Hue", "Distort", "Flip", "Kaleido", "Mirror", "Twitch", "Trails"];
pub const COMP_SIZES: &[(u32, u32)] = &[(1280, 720), (1920, 1080), (3840, 2160), (1024, 768), (1080, 1920)];
// Record qualities: Arena's presets "H264 Low/Medium/High Quality" (default/Presets/Render and Record); bit rates estimated.
pub const RECORD_QUALITIES: &[(&str, f64)] = &[("Low Quality", 4000000.0), ("Medium Quality", 10000000.0), ("High Quality", 24000000.0)];
// Clip Target (manual: Clips > Trigger Settings)
pub const CLIP_TARGETS: &[&str] = &["Own Layer", "Active Layer", "Free Layer"];
pub const ALPHA_TYPES: &[&str] = &["Straight", "Premultiplied"];
pub const BEATLOOP_BEATS: &[f64] = &[0.25, 0.5, 1.0, 2.0, 4.0, 8.0];
// Clip colours ("its own nice pastelly highlight"); the shades are our own choice
pub const CLIP_COLORS: &[(&str, Option<&str>)] = &[("None", None), ("Red", Some("#d9756f")), ("Orange", Some("#dc9a62")), ("Yellow", Some("#d6c96a")), ("Green", Some("#84c68a")), ("Cyan", Some("#72c3cf")), ("Blue", Some("#7d9be0")), ("Purple", Some("#a887dc")), ("Pink", Some("#dc8ac0"))];
pub const AUTO_SIZES: &[&str] = &["Off", "Fill", "Fit", "Stretch"]; // layer Auto Size (manual: Layers > Layer Properties > Video)
pub const FRAME_RATES: &[u32] = &[60, 50, 30, 25, 24]; // besides "Auto"; Composition > Settings > FrameRate
pub const BIT_DEPTHS: &[u32] = &[8, 16]; // bits per channel
pub const DEFAULT_XF_BLEND: &str = "Alpha";
pub const DEFAULT_GROUP_BLEND: &str = "Alpha"; // "Groups default to Alpha blend mode with 100% opacity"
pub const OSC_IN_PORT: u16 = 7000; // Arena's default OSC ports
pub const OSC_OUT_PORT: u16 = 7001;

/// The settings of a video effect, or None for a name that isn't one.
pub fn effect(kind: &str) -> Option<&'static [Param]> {
    EFFECTS.iter().find(|e| e.0 == kind).map(|e| e.1)
}
pub fn audio_effect(kind: &str) -> Option<&'static [Param]> {
    AUDIO_EFFECTS.iter().find(|e| e.0 == kind).map(|e| e.1)
}
