//! What a show is made of. Saved as plain JSON with these field names, so shows made with earlier versions open
//! and go back out unchanged: a missing field gets its default, and a field this version doesn't know is kept in
//! `extra`. Choices (blend, play mode, ...) stay the texts from constants.rs for the same reason.
use super::anim::Anim;
use super::constants as K;
use super::uid;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

pub type Anims = BTreeMap<String, Anim>;
type Extra = Map<String, Value>;

/// Preferences that decide how new layers start.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Defaults {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_blend: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_transition: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dial {
    pub name: String,
    pub value: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Transform {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub rotation: f64,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for Transform {
    fn default() -> Self {
        Transform { x: 0.0, y: 0.0, scale: 1.0, rotation: 0.0, extra: Extra::new() }
    }
}

/// A clip is drawn at its own pixel size until Resize (`fit`) or the layer's Auto Size says otherwise.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipTransform {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub rotation: f64,
    pub opacity: f64,
    pub fit: String,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for ClipTransform {
    fn default() -> Self {
        ClipTransform { x: 0.0, y: 0.0, scale: 1.0, rotation: 0.0, opacity: 1.0, fit: "Original".into(), extra: Extra::new() }
    }
}

/// A video effect. The Text Block effect keeps its words and look in `extra`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Effect {
    pub id: String,
    pub kind: String,
    pub values: Vec<f64>,
    pub bypass: bool,
    pub mix: f64,
    pub blend: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anims: Option<Anims>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for Effect {
    fn default() -> Self {
        Effect { id: uid(), kind: String::new(), values: vec![], bypass: false, mix: 1.0, blend: "Alpha".into(), anims: None, extra: Extra::new() }
    }
}

impl Effect {
    pub fn new(kind: &str) -> Self {
        let mut e = Effect { kind: kind.into(), values: K::effect(kind).unwrap_or_default().iter().map(|p| p.1).collect(), ..Self::default() };
        if kind == "Text Block" {
            // Arena's TextEffect defaults: Arial, Bold, white
            e.extra = object(json!({ "text": "Arena Mixer", "font": K::TEXT_FONT_DEFAULT, "style": "Bold", "color": "#ffffff", "align": 0 }));
        }
        e
    }

    /// A setting's value. Animation is applied to the show beforehand (anim.rs).
    pub fn value(&self, i: usize) -> f64 {
        self.values.get(i).copied().or_else(|| K::effect(&self.kind)?.get(i).map(|p| p.1)).unwrap_or(0.0)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioEffect {
    pub id: String,
    pub kind: String,
    pub values: Vec<f64>,
    pub bypass: bool,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for AudioEffect {
    fn default() -> Self {
        AudioEffect { id: uid(), kind: String::new(), values: vec![], bypass: false, extra: Extra::new() }
    }
}

impl AudioEffect {
    pub fn new(kind: &str) -> Self {
        AudioEffect { kind: kind.into(), values: K::audio_effect(kind).unwrap_or_default().iter().map(|p| p.1).collect(), ..Self::default() }
    }
}

pub fn object(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

/// Where a clip's picture comes from. Each `type` has its own fields:
/// gen {gen, hue, scale} · video, image, audio {path} · text {kind, text, font, size, ...} (text.rs) ·
/// router {layer or group} · camera {label} · sequence {dir, files, fps} · effect.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Source(pub Map<String, Value>);

impl Source {
    pub fn new(v: Value) -> Self {
        Source(object(v))
    }
    pub fn generator(gen: &str, hue: f64) -> Self {
        Self::new(json!({ "type": "gen", "gen": gen, "hue": hue, "scale": 1 }))
    }
    /// A text field, "" when there is none.
    pub fn str(&self, key: &str) -> &str {
        self.0.get(key).and_then(Value::as_str).unwrap_or("")
    }
    pub fn num(&self, key: &str) -> Option<f64> {
        self.0.get(key).and_then(Value::as_f64)
    }
    pub fn set(&mut self, key: &str, v: impl Into<Value>) {
        self.0.insert(key.into(), v.into());
    }
    pub fn is(&self, kinds: &[&str]) -> bool {
        kinds.contains(&self.str("type"))
    }

    /// The name a new clip gets.
    pub fn name(&self) -> String {
        let last = |p: &str| p.rsplit('/').next().unwrap_or("").to_string();
        let or = |s: String, d: &str| if s.is_empty() { d.to_string() } else { s };
        match self.str("type") {
            "gen" => self.str("gen").into(),
            "text" if self.str("kind") == "animator" || !matches!(self.str("anim"), "" | "None") => "Text Animator".into(),
            "text" => "Text Block".into(),
            "effect" => "Effect Clip".into(),
            "router" if self.0.get("group").is_some_and(|g| !g.is_null() && *g != Value::Bool(false)) => "Group Router".into(),
            "router" => "Layer Router".into(),
            "camera" => or(self.str("label").into(), "Camera"),
            "sequence" => or(last(self.str("dir")), "Sequence"),
            _ => {
                let file = last(self.str("path"));
                match file.rsplit_once('.') {
                    Some((name, ext)) if !ext.is_empty() => name.into(),
                    _ => file,
                }
            }
        }
    }
}

/// Colour channel switches, exact size (0 = the picture's own), a blend mode of its own, how alpha is read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Video {
    pub r: bool,
    pub g: bool,
    pub b: bool,
    pub a: bool,
    pub width: f64,
    pub height: f64,
    pub blend: String,
    pub alpha_type: String,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for Video {
    fn default() -> Self {
        Video { r: true, g: true, b: true, a: true, width: 0.0, height: 0.0, blend: "Layer Determined".into(), alpha_type: "Straight".into(), extra: Extra::new() }
    }
}

/// An audio file sharing the slot, pan, and "strip audio".
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Audio {
    pub path: Option<String>,
    pub pan: f64,
    pub muted: bool,
    #[serde(flatten)]
    pub extra: Extra,
}

/// BeatLoopr.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BeatLoop {
    pub on: bool,
    pub beats: f64,
}

impl Default for BeatLoop {
    fn default() -> Self {
        BeatLoop { on: false, beats: 1.0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Clip {
    pub id: String,
    pub name: String,
    pub source: Source,
    pub speed: f64,
    /// 1 forward, -1 backward, 0 pause
    pub direction: i32,
    pub play_mode: String,
    pub trigger_style: String,
    pub beat_snap: String,
    pub play_mode_away: String,
    pub autopilot_loops: f64,
    pub autopilot_action: String,
    pub column_trigger: String,
    pub fader_start: bool,
    /// "Timeline", "BPM Sync" or "SMPTE"
    pub transport: String,
    pub beats: f64,
    /// Seconds; 0 for video and audio, whose files say how long they are.
    pub duration: f64,
    pub in_point: f64,
    pub out_point: f64,
    pub cues: Vec<Option<f64>>,
    pub transform: ClipTransform,
    pub volume: f64,
    pub effects: Vec<Effect>,
    /// Clip Target: Own / Active / Free Layer
    pub target: String,
    pub persistent: bool,
    pub color: Option<String>,
    /// null = the picture itself, {pos, fx} or {file}
    pub thumb: Option<Value>,
    pub video: Video,
    pub audio: Audio,
    pub audio_effects: Vec<AudioEffect>,
    /// For the Auto Pilot action "Play Specific Clip".
    pub autopilot_clip_id: Option<String>,
    pub beat_loop: BeatLoop,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smpte_offset: Option<f64>,
    /// The moment it starts by itself (see schedule.rs).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anims: Option<Anims>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dashboard: Option<Vec<Dial>>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for Clip {
    fn default() -> Self {
        Clip::new(Source::generator("Plasma", 0.0), None)
    }
}

impl Clip {
    pub fn new(source: Source, name: Option<&str>) -> Self {
        Clip {
            id: uid(),
            name: name.filter(|n| !n.is_empty()).map_or_else(|| source.name(), Into::into),
            speed: 1.0,
            direction: 1,
            play_mode: "Loop".into(),
            trigger_style: "Layer Determined".into(),
            beat_snap: "Composition Determined".into(),
            play_mode_away: "Restart".into(),
            autopilot_loops: K::AUTOPILOT_LOOPS_DEFAULT,
            autopilot_action: "Layer Determined".into(),
            column_trigger: "Layer Determined".into(),
            fader_start: false,
            transport: "Timeline".into(),
            beats: 8.0,
            duration: if source.is(&["video", "audio"]) { 0.0 } else { K::GEN_DURATION },
            in_point: 0.0,
            out_point: 1.0,
            cues: vec![None; K::CUE_POINTS],
            transform: ClipTransform::default(),
            volume: 1.0,
            effects: vec![],
            target: "Composition Determined".into(),
            persistent: false,
            color: None,
            thumb: None,
            video: Video::default(),
            audio: Audio::default(),
            audio_effects: vec![],
            autopilot_clip_id: None,
            beat_loop: BeatLoop::default(),
            smpte_offset: None,
            start_at: None,
            anims: None,
            dashboard: None,
            extra: Extra::new(),
            source,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Transition {
    pub duration: f64,
    pub blend: String,
}

impl Default for Transition {
    fn default() -> Self {
        Transition { duration: 0.0, blend: K::DEFAULT_TRANSITION_BLEND.into() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Layer {
    pub id: String,
    pub name: String,
    pub opacity: f64,
    /// Layer Master: opacity and volume together (help 'masterSlider')
    pub master: f64,
    pub blend: String,
    pub bypass: bool,
    pub solo: bool,
    /// Crossfader side "A" or "B"
    pub bus: Option<String>,
    pub volume: f64,
    pub transition: Transition,
    pub autopilot: String,
    pub autopilot_random: String,
    pub skip_empty: bool,
    pub mask: String,
    pub ignore_column_trigger: bool,
    pub fader_start: bool,
    pub locked: bool,
    pub transform: Transform,
    pub trigger_style: String,
    pub effects: Vec<Effect>,
    /// 0 = composition size
    pub width: f64,
    pub height: f64,
    pub auto_size: String,
    /// "Trigger first clip on load"
    pub trigger_first: bool,
    /// Id of the group this layer is in.
    pub group: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anims: Option<Anims>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dashboard: Option<Vec<Dial>>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for Layer {
    fn default() -> Self {
        Layer::new(0, &Defaults::default())
    }
}

impl Layer {
    pub fn new(i: usize, d: &Defaults) -> Self {
        Layer {
            id: uid(),
            name: format!("Layer {}", i + 1),
            opacity: 1.0,
            master: 1.0,
            blend: d.default_blend.clone().filter(|b| !b.is_empty()).unwrap_or_else(|| K::DEFAULT_LAYER_BLEND.into()),
            bypass: false,
            solo: false,
            bus: None,
            volume: 1.0,
            transition: Transition { duration: d.default_transition.unwrap_or(0.0), ..Transition::default() },
            autopilot: "Off".into(),
            autopilot_random: "Other".into(),
            skip_empty: true,
            mask: "Disabled".into(),
            ignore_column_trigger: false,
            fader_start: false,
            locked: false,
            transform: Transform::default(),
            trigger_style: "Composition Determined".into(),
            effects: vec![],
            width: 0.0,
            height: 0.0,
            auto_size: "Off".into(),
            trigger_first: false,
            group: None,
            anims: None,
            dashboard: None,
            extra: Extra::new(),
        }
    }
}

/// A group is a little sub-composition (manual: Groups): its layers blend with each other on a blank canvas, and
/// the flat result blends into the composition with the group's own blend mode and opacity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub blend: String,
    pub opacity: f64,
    pub master: f64,
    pub volume: f64,
    pub speed: f64,
    pub bypass: bool,
    pub solo: bool,
    pub bus: Option<String>,
    pub ignore_column_trigger: bool,
    pub locked: bool,
    pub transform: Transform,
    pub effects: Vec<Effect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anims: Option<Anims>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dashboard: Option<Vec<Dial>>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for Group {
    fn default() -> Self {
        Group::new(1)
    }
}

impl Group {
    pub fn new(n: usize) -> Self {
        Group {
            id: uid(),
            name: format!("Group {n}"),
            blend: K::DEFAULT_GROUP_BLEND.into(),
            opacity: 1.0,
            master: 1.0,
            volume: 1.0,
            speed: 1.0,
            bypass: false,
            solo: false,
            bus: None,
            ignore_column_trigger: false,
            locked: false,
            transform: Transform::default(),
            effects: vec![],
            anims: None,
            dashboard: None,
            extra: Extra::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Column {
    #[serde(default = "uid")]
    pub id: String,
    pub name: String,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Column {
    pub fn new(name: String) -> Self {
        Column { id: uid(), name, extra: Extra::new() }
    }
}

/// `clips[layer][column]`: one row per layer, one slot per column.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Deck {
    #[serde(default = "uid")]
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub clips: Vec<Vec<Option<Clip>>>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Deck {
    pub fn empty(name: String, layers: usize, columns: usize) -> Self {
        Deck { id: uid(), name, clips: vec![vec![None; columns]; layers], extra: Extra::new() }
    }
}

/// A clip shown in the same slot of every deck.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Persistent {
    pub layer: usize,
    pub col: usize,
    pub clip: Clip,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompAutopilot {
    pub target: String,
    pub duration: String,
    pub amount: f64,
    pub random: String,
    #[serde(rename = "loop")]
    pub looping: bool,
}

impl Default for CompAutopilot {
    fn default() -> Self {
        CompAutopilot { target: "Off".into(), duration: "Beats".into(), amount: 16.0, random: "Other".into(), looping: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Crossfader {
    pub phase: f64,
    pub curve: String,
    pub behaviour: String,
    pub blend: String,
}

impl Default for Crossfader {
    fn default() -> Self {
        Crossfader { phase: K::XF_DEFAULT, curve: "Linear".into(), behaviour: "Cut".into(), blend: K::DEFAULT_XF_BLEND.into() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tempo {
    pub bpm: f64,
}

/// A composition. Layer 0 is at the bottom.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Comp {
    pub version: u32,
    pub name: String,
    pub width: f64,
    pub height: f64,
    pub decks: Vec<Deck>,
    pub deck: usize,
    pub layers: Vec<Layer>,
    pub columns: Vec<Column>,
    pub master: f64,
    pub speed: f64,
    pub bypass: bool,
    pub volume: f64,
    pub beat_snap: String,
    pub trigger_style: String,
    pub clip_target: String,
    pub persistent: Vec<Persistent>,
    pub groups: Vec<Group>,
    pub audio_effects: Vec<AudioEffect>,
    pub autopilot: CompAutopilot,
    pub dashboard: Vec<Dial>,
    pub crossfader: Crossfader,
    pub description: String,
    /// "Auto" or a number
    pub frame_rate: Value,
    pub bit_depth: u32,
    pub tempo: Tempo,
    pub effects: Vec<Effect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anims: Option<Anims>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for Comp {
    fn default() -> Self {
        Comp::example(&Defaults::default())
    }
}

pub fn new_dashboard() -> Vec<Dial> {
    (1..=K::DASHBOARD_SIZE).map(|i| Dial { name: format!("Link {i}"), value: 0.0 }).collect()
}

type Row = &'static [(&'static str, f64)];

/// The example show: (deck, rows from the bottom layer up). Content counts follow default/Example.avc.
const EXAMPLE_DECKS: [(&str, [Row; 3]); 4] = [
    ("Footage", [
        &[("Plasma", 0.6), ("Sweep", 0.9), ("Tunnel", 0.55), ("Plasma", 0.05), ("Sweep", 0.3)],
        &[("Rings", 0.5), ("Line Scape", 0.8), ("Spinner", 0.1), ("Waves", 0.15), ("Dots", 0.7)],
        &[("Dots", 0.95), ("Waves", 0.4), ("Bars", 0.0), ("Rings", 0.25), ("Strobe", 0.6)],
    ]),
    ("Audio Visual", [
        &[("Checker", 0.0), ("Checker", 0.15), ("Checker", 0.3), ("Checker", 0.45), ("Checker", 0.6), ("Checker", 0.75)],
        &[("Bars", 0.55), ("Bars", 0.65), ("Bars", 0.75), ("Bars", 0.85), ("Bars", 0.95), ("Bars", 0.05)],
        &[("Waves", 0.1), ("Waves", 0.2), ("Waves", 0.3), ("Waves", 0.4), ("Waves", 0.5), ("Waves", 0.6)],
    ]),
    ("Generators", [
        &[("Plasma", 0.8), ("Spinner", 0.0), ("Line Scape", 0.5), ("Spinner", 0.6), ("Sweep", 0.45)],
        &[("Rings", 0.1), ("Dots", 0.3), ("Line Scape", 0.6), ("Static", 0.0)],
        &[("Static", 0.0), ("Strobe", 0.0), ("Line Scape", 0.7)],
    ]),
    ("Wire", [&[("Tunnel", 0.2)], &[("Line Scape", 0.35)], &[]]),
];

impl Comp {
    /// The show a first start opens with.
    pub fn example(d: &Defaults) -> Self {
        let mut c = Comp::empty(d);
        c.name = "Example".into();
        for (dial, name) in c.dashboard.iter_mut().zip(K::EXAMPLE_DASHBOARD) {
            dial.name = (*name).into();
        }
        c.decks = EXAMPLE_DECKS
            .iter()
            .map(|(name, rows)| {
                let mut deck = Deck::empty((*name).into(), K::NUM_LAYERS, K::NUM_COLUMNS);
                for (row, clips) in deck.clips.iter_mut().zip(rows) {
                    for (slot, (gen, hue)) in row.iter_mut().zip(*clips) {
                        *slot = Some(Clip::new(Source::generator(gen, *hue), None));
                    }
                }
                deck
            })
            .collect();
        c
    }

    /// A new, empty show.
    pub fn empty(d: &Defaults) -> Self {
        Comp {
            version: 2,
            name: "Untitled".into(),
            width: K::COMP_W,
            height: K::COMP_H,
            decks: vec![Deck::empty("Deck 1".into(), K::NUM_LAYERS, K::NUM_COLUMNS)],
            deck: 0,
            layers: (0..K::NUM_LAYERS).map(|i| Layer::new(i, d)).collect(),
            columns: (1..=K::NUM_COLUMNS).map(|i| Column::new(format!("Column {i}"))).collect(),
            master: 1.0,
            speed: 1.0,
            bypass: false,
            volume: 1.0,
            beat_snap: "None".into(), // Arena's default (choice id 1); default/Example.avc itself uses 1 Bar
            trigger_style: "Normal".into(),
            clip_target: "Own Layer".into(),
            persistent: vec![],
            groups: vec![],
            audio_effects: vec![],
            autopilot: CompAutopilot::default(),
            dashboard: new_dashboard(),
            crossfader: Crossfader::default(),
            description: String::new(),
            frame_rate: "Auto".into(),
            bit_depth: 8,
            tempo: Tempo { bpm: K::EXAMPLE_TEMPO },
            effects: vec![],
            anims: None,
            extra: Extra::new(),
        }
    }
}
