//! Preferences, in the words of 0.4.1's settings.json. What this version doesn't know is kept as it was.
use super::constants as K;
use super::dmx::{default_types, FixtureType};
use super::envelope::Envelope;
use super::shortcuts::{default_keys, Bindings, MidiClock};
use super::types::{Clip, Defaults};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// A transform under a name.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Placement {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub rotation: f64,
    pub ax: f64,
    pub ay: f64,
}

impl Default for Placement {
    fn default() -> Self {
        Placement { x: 0.0, y: 0.0, scale: 1.0, rotation: 0.0, ax: 0.0, ay: 0.0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Osc {
    #[serde(rename = "in")]
    pub input: bool,
    pub in_port: u16,
    #[serde(rename = "out")]
    pub output: bool,
    pub out_host: String,
    pub out_port: u16,
}

impl Default for Osc {
    fn default() -> Self {
        Osc { input: false, in_port: K::OSC_IN_PORT, output: false, out_host: "127.0.0.1".into(), out_port: K::OSC_OUT_PORT }
    }
}

/// Art-Net
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dmx {
    #[serde(rename = "in")]
    pub input: bool,
    /// Subnet × 16 + universe
    pub universe: u16,
    #[serde(rename = "out")]
    pub output: bool,
    /// Where to send; the whole network when empty.
    pub host: String,
}

/// SMPTE timecode from the sound input
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timecode {
    pub on: bool,
    pub test: bool,
    pub fps: f64,
}

impl Default for Timecode {
    fn default() -> Self {
        Timecode { on: false, test: false, fps: 25.0 }
    }
}

/// What is drawn over the picture of the output screens
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Marks {
    pub test_card: bool,
    pub fps: bool,
    /// What is shown, and the sizes of the display and the window
    pub info: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// What new layers start with.
    #[serde(flatten)]
    pub layers: Defaults,
    // what new clips start with
    pub default_clip_speed: f64,
    pub default_play_mode: String,
    pub default_transport: String,
    pub default_beat_snap: String,
    pub default_trigger_style: String,
    /// Percent
    pub nudge_range: f64,
    pub primary: String,
    /// Squares behind the see-through parts of the preview
    pub checker: bool,
    /// "Full" or "Half"
    pub render_scale: String,
    pub ui_scale: f64,
    pub clip_scale: f64,
    pub show_crossfader: bool,
    pub show_transition: bool,
    pub show_layer_transport: bool,
    pub reopen_last: bool,
    pub autosave: bool,
    /// The clips can be heard.
    pub audio: bool,
    /// One of `K::RECORD_QUALITIES`
    pub record_quality: String,
    pub record_audio: bool,
    /// "Composition" or "Preview"
    pub record_source: String,
    /// One of `K::AFTER_RECORDING`
    pub after_recording: String,
    pub last_composition: Option<String>,
    /// By the kind of effect and the name; "Default" is what a new effect starts with.
    pub fx_presets: BTreeMap<String, BTreeMap<String, Vec<f64>>>,
    pub transform_presets: BTreeMap<String, Placement>,
    pub envelopes: BTreeMap<String, Envelope>,
    pub shortcuts: Bindings,
    /// The keys everyone starts with have been put in.
    pub key_preset: Option<String>,
    pub midi: MidiClock,
    pub osc: Osc,
    pub dmx: Dmx,
    pub timecode: Timecode,
    pub output: Marks,
    /// The kinds of light there are.
    pub fixture_types: Vec<FixtureType>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            layers: Defaults::default(),
            default_clip_speed: 1.0,
            default_play_mode: "Loop".into(),
            default_transport: "Timeline".into(),
            default_beat_snap: "Composition Determined".into(),
            default_trigger_style: "Layer Determined".into(),
            nudge_range: K::NUDGE_RANGE_DEFAULT,
            primary: "#81fed2".into(),
            checker: true,
            render_scale: "Full".into(),
            ui_scale: 1.0,
            clip_scale: 1.0,
            show_crossfader: true,
            show_transition: true,
            show_layer_transport: false,
            reopen_last: true,
            autosave: true,
            audio: true,
            record_quality: "Medium Quality".into(),
            record_audio: true,
            record_source: "Composition".into(),
            after_recording: K::AFTER_RECORDING[1].into(),
            last_composition: None,
            fx_presets: BTreeMap::new(),
            transform_presets: BTreeMap::new(),
            envelopes: BTreeMap::new(),
            shortcuts: Bindings::default(),
            key_preset: None,
            midi: MidiClock::default(),
            osc: Osc::default(),
            dmx: Dmx::default(),
            timecode: Timecode::default(),
            output: Marks::default(),
            fixture_types: default_types(),
            extra: Map::new(),
        }
    }
}

impl Settings {
    pub fn open(v: Value) -> Result<Self, String> {
        let Value::Object(mut v) = v else { return Err("not a list of settings".into()) };
        v.retain(|_, v| !v.is_null());
        serde_json::from_value(v.into()).map_err(|e| e.to_string())
    }

    /// A new clip with the person's own defaults.
    pub fn new_clip(&self, clip: Clip) -> Clip {
        Clip {
            play_mode: self.default_play_mode.clone(),
            transport: self.default_transport.clone(),
            beat_snap: self.default_beat_snap.clone(),
            trigger_style: self.default_trigger_style.clone(),
            speed: if clip.source.is(&["gen"]) { self.default_clip_speed } else { clip.speed },
            ..clip
        }
    }

    /// Arena's own keys, once; keys that are in use already stay.
    pub fn first_keys(&mut self) {
        if self.key_preset.is_none() {
            let new: Vec<_> = default_keys().into_iter().filter(|n| self.shortcuts.key.iter().all(|b| b.src != n.src)).collect();
            self.shortcuts.key.extend(new);
            self.key_preset = Some("Default".into());
        }
    }

    /// The original preferences. Shortcuts, presets and the last show are not touched.
    pub fn reset(&mut self) {
        let old = std::mem::take(self);
        *self = Settings { last_composition: old.last_composition, fx_presets: old.fx_presets, transform_presets: old.transform_presets, envelopes: old.envelopes, shortcuts: old.shortcuts, key_preset: old.key_preset, fixture_types: old.fixture_types, extra: old.extra, ..Default::default() };
    }

    /// How large the picture is worked out.
    pub fn size(&self) -> f64 {
        if self.render_scale == "Half" { 0.5 } else { 1.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_older_file_is_read_and_nothing_in_it_is_lost() {
        let old = json!({ "defaultBlend": "Alpha", "defaultTransition": 2, "nudgeRange": 7, "lastComposition": null, "uiScale": 1, "osc": { "in": true, "inPort": 7010 }, "audio": true, "record": { "fps": [1, 2] }, "shortcuts": { "key": [{ "src": "key:KeyB", "target": "comp:bypass", "piano": true }] },
            "fxPresets": { "Blur": { "Default": [0.5, 1] } }, "transformPresets": { "Left": { "x": -480, "y": 0, "scale": 0.5, "rotation": 0, "ax": 0, "ay": 0 } } });
        let s = Settings::open(old.clone()).unwrap();
        assert_eq!((s.layers.default_blend.as_deref(), s.layers.default_transition, s.nudge_range, s.ui_scale), (Some("Alpha"), Some(2.0), 7.0, 1.0));
        assert_eq!((s.fx_presets["Blur"]["Default"][0], s.transform_presets["Left"].x), (0.5, -480.0));
        assert_eq!(s.extra.keys().collect::<Vec<_>>(), ["record"]);
        assert_eq!((s.osc.input, s.osc.in_port, s.osc.out_port, s.shortcuts.key[0].piano), (true, 7010, 7001, true));
        let new = serde_json::to_value(&s).unwrap();
        assert_eq!((&new["record"], &new["shortcuts"]["key"], &new["defaultBlend"]), (&old["record"], &old["shortcuts"]["key"], &old["defaultBlend"]));
        assert_eq!(Settings::open(new).unwrap(), s);
        assert!(Settings::open(json!([])).is_err());
    }
}
