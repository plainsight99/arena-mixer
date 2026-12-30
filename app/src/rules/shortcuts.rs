//! Keyboard, MIDI, DMX and OSC shortcuts with a learn mode, modelled on Arena's shortcut presets
//! (default/Shortcuts/*.xml) and the manual's shortcut chapters: a source (key, MIDI message, DMX channel, OSC
//! address) drives a target (clip, column, layer fader, ...) through a binding with options.
use super::settings::Settings;
use super::constants as K;
use super::model::{self as M, clip_at, Runtime};
use super::types::{Clip, Comp};
use super::{digits, fits, round};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Key,
    Midi,
    Dmx,
    Osc,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Key, Kind::Midi, Kind::Dmx, Kind::Osc];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Key => "Keyboard",
            Kind::Midi => "MIDI",
            Kind::Dmx => "DMX",
            Kind::Osc => "OSC",
        }
    }

    /// Arena's own prompts (strings at 0x103026411 / 0x10302642f)
    fn prompt(self) -> &'static str {
        match self {
            Kind::Key => "Press a key on your keyboard.",
            Kind::Midi => "Press MIDI note or dial MIDI controller.",
            Kind::Dmx => "Move a fader on your lighting desk.",
            Kind::Osc => "Send an OSC message.",
        }
    }
}

// Options of a binding (manual: Keyboard Shortcuts, MIDI Shortcuts)
pub const BUTTON_MODES: &[&str] = &["Toggle", "Value", "Velocity", "Mouse"]; // a button on a slider
pub const CC_MODES: &[&str] = &["Absolute", "Button", "Relative", "Fake Relative"];
pub const SCOPES: &[(&str, &str)] = &[("position", "By Position"), ("this", "This Clip / Layer"), ("selected", "Selected Clip / Layer")];
pub const ITEMS: &[(&str, &str)] = &[("next", "Select Next Item"), ("prev", "Select Previous Item"), ("random", "Random Item")];

fn no(b: &bool) -> bool {
    !b
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Binding {
    pub src: String,
    pub target: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// The clip or layer a binding of scope "this" follows.
    #[serde(rename = "ref", skip_serializing_if = "Option::is_none")]
    pub follows: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// Mouse mode: "Horizontal" or "Vertical"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub axis: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steps: Option<f64>,
    #[serde(skip_serializing_if = "no")]
    pub invert: bool,
    #[serde(skip_serializing_if = "no")]
    pub piano: bool,
    #[serde(rename = "loop", skip_serializing_if = "no")]
    pub looping: bool,
    /// Shortcut Groups: "next", "prev", "random" or one item of the group.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<Value>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Binding {
    pub fn new(src: &str, target: &str) -> Self {
        Binding { src: src.into(), target: target.into(), ..Self::default() }
    }
    fn range(&self) -> (f64, f64) {
        (self.min.unwrap_or(0.0), self.max.unwrap_or(1.0))
    }
    fn is(&self, mode: &str) -> bool {
        self.mode.as_deref() == Some(mode)
    }
    fn scope(&self) -> &str {
        self.scope.as_deref().unwrap_or("position")
    }
}

/// The saved bindings of every kind.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bindings {
    #[serde(deserialize_with = "list_or_map")]
    pub key: Vec<Binding>,
    #[serde(deserialize_with = "list_or_map")]
    pub midi: Vec<Binding>,
    #[serde(deserialize_with = "list_or_map")]
    pub dmx: Vec<Binding>,
    #[serde(deserialize_with = "list_or_map")]
    pub osc: Vec<Binding>,
}

/// Older settings stored a map {source: target}.
fn list_or_map<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Binding>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        List(Vec<Binding>),
        Map(Map<String, Value>),
    }
    Ok(match Saved::deserialize(d)? {
        Saved::List(l) => l,
        Saved::Map(m) => m.iter().map(|(src, target)| Binding::new(src, target.as_str().unwrap_or(""))).collect(),
    })
}

impl Bindings {
    pub fn of(&self, kind: Kind) -> &[Binding] {
        match kind {
            Kind::Key => &self.key,
            Kind::Midi => &self.midi,
            Kind::Dmx => &self.dmx,
            Kind::Osc => &self.osc,
        }
    }
    pub fn of_mut(&mut self, kind: Kind) -> &mut Vec<Binding> {
        match kind {
            Kind::Key => &mut self.key,
            Kind::Midi => &mut self.midi,
            Kind::Dmx => &mut self.dmx,
            Kind::Osc => &mut self.osc,
        }
    }
}

/// What an input did: a value 0..1, whether it counts as pressed, whether it is a fader or knob, and the raw
/// value 0..127.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub value: f64,
    pub pressed: bool,
    pub continuous: bool,
    pub raw: f64,
}

impl Event {
    pub fn button(value: f64, pressed: bool) -> Self {
        Event { value, pressed, continuous: false, raw: 0.0 }
    }
    pub fn press(down: bool) -> Self {
        Self::button(if down { 1.0 } else { 0.0 }, down)
    }
}

/// MIDI bytes as a source and an event.
pub fn parse_midi(bytes: &[u8]) -> Option<(String, Event)> {
    let at = |i| bytes.get(i).copied().unwrap_or(0);
    let (kind, ch, d1, d2) = (at(0) & 0xf0, at(0) & 0x0f, at(1), at(2));
    let (value, raw) = (f64::from(d2) / 127.0, f64::from(d2));
    match kind {
        0x90 | 0x80 => {
            let on = kind == 0x90 && d2 > 0;
            Some((format!("midi:n:{ch}:{d1}"), Event { value: if on { value } else { 0.0 }, pressed: on, continuous: false, raw }))
        }
        0xb0 => Some((format!("midi:c:{ch}:{d1}"), Event { value, pressed: d2 >= 64, continuous: true, raw })),
        _ => None,
    }
}

/// Arena's "APC MINI MK II" preset (default/Shortcuts/MIDI/APC MINI MK II.xml), decoded: clip pads note =
/// (clip-1)*8 + (layer-1); layer bypass note 100+layer-1; column note 120-column; composition bypass note 122;
/// layer faders CC 48+layer-1; master fader CC 56. All on channel 1.
pub fn apc_mini_mk2() -> Vec<Binding> {
    let mut list = Vec::new();
    let mut add = |src: String, target: String| list.push(Binding::new(&src, &target));
    for l in 0..8 {
        for c in 0..8 {
            add(format!("midi:n:0:{}", c * 8 + l), format!("clip:{l}:{c}"));
        }
        add(format!("midi:n:0:{}", 100 + l), format!("layer:{l}:bypass"));
        add(format!("midi:n:0:{}", 119 - l), format!("column:{l}"));
        add(format!("midi:c:0:{}", 48 + l), format!("layer:{l}:master"));
    }
    add("midi:n:0:122".into(), "comp:bypass".into());
    add("midi:c:0:56".into(), "comp:master".into());
    list
}

/// Arena's "Default" keyboard preset. Shift + a key acts on the composition; a plain key acts on the selected
/// layer; P moves the selected clip. A key on a fader works in Mouse mode: hold it and move the mouse.
pub fn default_keys() -> Vec<Binding> {
    let key = |src: &str, target: &str| Binding::new(&format!("key:{src}"), target);
    let sel = |src: &str, target: &str| Binding { scope: Some("selected".into()), ..key(src, target) };
    let mouse = |b: Binding, axis: &str| Binding { mode: Some("Mouse".into()), axis: Some(axis.into()), ..b };
    let mut list: Vec<Binding> = (0..9).map(|i| key(&format!("Shift+Digit{}", i + 1), &format!("column:{i}"))).collect();
    list.extend([
        key("Shift+ArrowRight", "column:next"),
        key("Shift+ArrowLeft", "column:prev"),
        key("Shift+KeyX", "comp:clear"),
        key("Shift+KeyB", "comp:bypass"),
        mouse(key("Shift+KeyM", "comp:master"), "Horizontal"),
    ]);
    list.extend((0..3).map(|i| key(&format!("Digit{}", i + 1), &format!("layer:{i}:select"))));
    list.extend("QWERTYUI".chars().enumerate().map(|(c, k)| sel(&format!("Key{k}"), &format!("layer:0:clip:{c}"))));
    list.extend([
        sel("ArrowRight", "layer:0:next"),
        sel("ArrowLeft", "layer:0:prev"),
        sel("KeyX", "layer:0:clear"),
        sel("KeyB", "layer:0:bypass"),
        sel("KeyS", "layer:0:solo"),
        mouse(sel("KeyM", "layer:0:master"), "Vertical"),
        mouse(sel("KeyA", "layer:0:volume"), "Vertical"),
        mouse(sel("KeyV", "layer:0:opacity"), "Vertical"),
        mouse(key("KeyP", "clipsel:x"), "Horizontal"),
        mouse(key("KeyP", "clipsel:y"), "Vertical"),
        key("Space", "tempo:tap"),
        key("Slash", "tempo:resync"),
        key("Period", "tempo:double"),
        key("Comma", "tempo:half"),
    ]);
    list
}

// ---------- names ----------
/// Human label for a target id.
pub fn target_label(t: &str, comp: &Comp) -> String {
    let p: Vec<&str> = t.split(':').collect();
    let at = |i: usize| p.get(i).copied().unwrap_or("");
    let n = |i: usize| digits(at(i)).unwrap_or(0);
    let or = |name: Option<&str>, kind: &str, i: usize| name.filter(|n| !n.is_empty()).map_or_else(|| format!("{kind} {}", i + 1), Into::into);
    let layer = |i: usize| if at(i) == "sel" { "Selected layer".into() } else { or(comp.layers.get(n(i)).map(|l| &*l.name), "Layer", n(i)) };
    let column = |i: usize| or(comp.columns.get(n(i)).map(|c| &*c.name), "Column", n(i));
    match (p[0], at(1)) {
        ("clip", "sel") => "Selected clip".into(),
        ("clip", _) => format!("{} · {}", layer(1), column(2)),
        ("column", "next") => "Next column".into(),
        ("column", "prev") => "Previous column".into(),
        ("column", "select") => "Column select".into(),
        ("column", _) => column(1),
        ("layer", _) => format!("{} {}", layer(1), match at(2) {
            "clipselect" => "clip select".into(),
            "clip" => format!("clip {}", n(3) + 1),
            what => what.to_string(),
        }),
        ("clipsel", axis) => format!("Selected clip Position {}", axis.to_uppercase()),
        ("comp", what) => format!("Composition {what}"),
        ("group", _) => {
            let name = or(comp.groups.get(n(1)).map(|g| &*g.name), "Group", n(1));
            format!("{name} {}{}", at(2), if p.len() > 3 { format!(" {}", n(3) + 1) } else { String::new() })
        }
        ("xf", "phase") => "Crossfader".into(),
        ("xf", "curve") => "Crossfader curve".into(),
        ("xf", side) => format!("Crossfader side {}", side.to_uppercase()),
        ("tempo", what) => format!("Tempo {what}"),
        ("dash", _) => or(comp.dashboard.get(n(1)).map(|d| &*d.name), "Dashboard", n(1)),
        ("deck", "next") => "Next deck".into(),
        ("deck", "prev") => "Previous deck".into(),
        ("deck", "select") => "Deck select".into(),
        ("deck", _) => format!("Deck {}", n(1) + 1),
        ("dir", _) => "Clip direction".into(),
        _ => t.into(),
    }
}

/// Human label for a source id.
pub fn source_label(s: &str) -> String {
    let p: Vec<&str> = s.split(':').collect();
    match &p[..] {
        ["key", code] => {
            // Arena shows a shifted number key by its symbol ("shift + !") and the arrows as "cursor right"
            let (shift, code) = code.strip_prefix("Shift+").map_or((false, *code), |c| (true, c));
            let name = if let Some(d) = code.strip_prefix("Digit").and_then(digits).filter(|d| *d < 10) {
                if shift { ")!@#$%^&*("[d..=d].to_string() } else { d.to_string() }
            } else if let Some(arrow) = code.strip_prefix("Arrow") {
                format!("cursor {}", arrow.to_lowercase())
            } else {
                match code {
                    "Space" => "spacebar",
                    "Slash" => "/",
                    "Period" => ".",
                    "Comma" => ",",
                    c => c.strip_prefix("Key").unwrap_or(c),
                }
                .into()
            };
            if shift { format!("shift + {name}") } else { name }
        }
        ["midi", kind, ch, number] => {
            let ch = digits(ch).unwrap_or(0);
            format!("{} {number}{}", if *kind == "n" { "Note" } else { "CC" }, if ch > 0 { format!(" ch{}", ch + 1) } else { String::new() })
        }
        ["dmx", ch] => format!("DMX {}", digits(ch).unwrap_or(0) + 1),
        ["osc", ..] => s[4..].into(),
        _ => s.into(),
    }
}

// ---------- kinds of targets ----------
fn any(patterns: &[&str], t: &str) -> bool {
    patterns.iter().any(|p| fits(p, t, ':').is_some())
}

/// Sliders: take a value 0..1.
pub fn is_fader(t: &str) -> bool {
    const FADERS: &[&str] = &[
        "layer:#:opacity", "layer:#:master", "layer:#:volume", "group:#:opacity", "group:#:master", "comp:master", "comp:speed", "xf:phase", "dash:#", "tempo:bpm",
        "clipsel:x", "clipsel:y",
    ];
    any(FADERS, t)
}

/// On/off buttons.
pub fn is_toggle(t: &str) -> bool {
    any(&["layer:#:bypass", "layer:#:solo", "group:#:bypass", "group:#:solo", "comp:bypass", "tempo:pause"], t)
}

/// What is selected (or shown in the Preview Monitor).
#[derive(Clone, Debug, PartialEq)]
pub enum Selection {
    Comp,
    Group(String),
    Layer(usize),
    Clip(usize, usize),
}

impl Selection {
    fn layer(&self) -> usize {
        match self {
            Selection::Layer(l) | Selection::Clip(l, _) => *l,
            _ => 0,
        }
    }
}

/// Shortcut Groups: the items of a radio button row or dropdown, and the one that is on.
struct Choice {
    items: Vec<Value>,
    now: Value,
}

/// What the shortcuts have to remember between two messages.
#[derive(Default)]
struct Held {
    /// Fake Relative: the value a knob sent last time.
    last_raw: HashMap<String, f64>,
    /// Shortcut Groups in Piano mode: what to go back to on release.
    piano_back: HashMap<String, Value>,
    /// Mouse mode: bindings whose key is held, with their targets.
    mouse: Vec<(Binding, String)>,
    /// One key on several items of a group: which one was last.
    cycle: HashMap<String, usize>,
    /// CC used as a button: was it above the middle?
    cc_down: HashMap<String, bool>,
    /// Keys that are down, and the source their press was sent as.
    keys: HashMap<String, String>,
    /// When the last MIDI Clock ticks came (seconds).
    ticks: Vec<f64>,
    /// Pad lights sent last.
    lights: HashMap<String, u8>,
}

/// Preferences > MIDI
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MidiClock {
    pub clock: bool,
    /// "Start/Stop" (or empty): Stop from the master pauses the beat.
    pub clock_stop: String,
}

#[derive(Default)]
pub struct Learn {
    pub kind: Option<Kind>,
    pub target: Option<String>,
    /// The shortcut that gets the next key or control in place of its own.
    pub again: Option<usize>,
}

/// A key press as the window reports it. `code` is the place on the keyboard ("KeyA", "Digit1").
#[derive(Clone, Copy, Debug, Default)]
pub struct KeyPress<'a> {
    pub code: &'a str,
    pub shift: bool,
    pub alt: bool,
    /// Cmd or Ctrl
    pub command: bool,
}

/// A running show with what is selected and the shortcuts that play it.
pub struct Session {
    pub comp: Comp,
    pub rt: Runtime,
    pub sel: Selection,
    pub preview: Option<Selection>,
    pub learn: Learn,
    pub settings: Settings,
    /// Advanced Output. It belongs to the computer and its projectors, not to the show.
    pub screens: Vec<super::output::Screen>,
    /// The last thing worth telling, for the status bar.
    pub status: String,
    held: Held,
}

/// The output range of a Position shortcut: one composition width or height either way.
fn span(comp: &Comp, axis: &str) -> f64 {
    2.0 * if axis == "x" { comp.width } else { comp.height }
}

impl Session {
    pub fn new(comp: Comp) -> Self {
        Session {
            rt: Runtime::new(&comp),
            comp,
            sel: Selection::Comp,
            preview: None,
            learn: Learn::default(),
            settings: Settings::default(),
            screens: vec![],
            status: String::new(),
            held: Held::default(),
        }
    }

    pub fn select(&mut self, s: Selection) {
        self.preview = Some(s.clone());
        self.sel = s;
    }

    // ---------- clips ----------
    /// A press on a clip slot, by its trigger style.
    pub fn trigger_cell(&mut self, layer: usize, col: usize) {
        let Some(clip) = clip_at(&self.comp, self.comp.deck, layer, col) else { return };
        let playing = M::playing_layer(&self.rt, self.comp.deck, layer, col);
        match playing.filter(|_| M::effective_trigger_style(&self.comp, layer, clip) == "Toggle") {
            Some(at) => M::clear_layer(&self.comp, &mut self.rt, at),
            None => {
                M::trigger(&self.comp, &mut self.rt, layer, col);
            }
        }
    }

    /// The press ended: Piano clips stop.
    pub fn release_cell(&mut self, layer: usize, col: usize) {
        let Some(clip) = clip_at(&self.comp, self.comp.deck, layer, col) else { return };
        if M::effective_trigger_style(&self.comp, layer, clip) == "Piano" {
            if let Some(at) = M::playing_layer(&self.rt, self.comp.deck, layer, col) {
                M::clear_layer(&self.comp, &mut self.rt, at);
            }
        }
    }

    fn cell(&mut self, layer: usize, col: usize, pressed: bool) {
        if pressed {
            self.trigger_cell(layer, col);
        } else {
            self.release_cell(layer, col);
        }
    }

    fn playing_slots(&self) -> impl Iterator<Item = (usize, M::Slot)> + '_ {
        let slot = |p: &M::Playing| M::slot_at(&self.comp, p.deck, p.row, p.col);
        self.rt.layers.iter().enumerate().filter_map(move |(i, l)| Some((i, slot(l.playing.as_ref()?)?)))
    }

    /// The direction of every playing clip: 1 forward, -1 backward, 0 pause.
    pub fn set_directions(&mut self, d: i32) {
        for (li, slot) in self.playing_slots().collect::<Vec<_>>() {
            if let Some(c) = slot.get_mut(&mut self.comp) {
                c.direction = d;
            }
            if let Some(p) = self.rt.layers[li].playing.as_mut().filter(|_| d != 0) {
                p.dir = d;
            }
        }
    }

    fn selected_clip(&self) -> Option<&Clip> {
        match self.sel {
            Selection::Clip(l, c) => clip_at(&self.comp, self.comp.deck, l, c),
            _ => None,
        }
    }

    // ---------- reading and moving targets ----------
    fn choice(&self, t: &str) -> Option<Choice> {
        let comp = &self.comp;
        let texts = |items: &[&str], now: &str| Some(Choice { items: items.iter().map(|i| (*i).into()).collect(), now: now.into() });
        let places = |items: Vec<usize>, now: Option<usize>| Some(Choice { items: items.into_iter().map(Into::into).collect(), now: now.into() });
        let p: Vec<&str> = t.split(':').collect();
        match p[..] {
            ["layer", l, what] => {
                let l = digits(l)?;
                let lay = comp.layers.get(l)?;
                match what {
                    "blend" => texts(K::BLENDS, &lay.blend),
                    "autopilot" => texts(K::AUTOPILOT, &lay.autopilot),
                    "autosize" => texts(K::AUTO_SIZES, &lay.auto_size),
                    // "you can trigger all the clips in that layer with a single control"
                    "clipselect" => places(M::row_columns(comp, comp.deck, l), self.rt.layers.get(l)?.playing.as_ref().map(|p| p.col)),
                    _ => None,
                }
            }
            ["column", "select"] => places(M::deck_columns(comp), M::current_column(comp, &self.rt)),
            ["deck", "select"] => places((0..comp.decks.len()).collect(), Some(comp.deck)),
            ["dir"] => {
                let now = self.playing_slots().next().and_then(|(_, s)| s.get(comp)).map_or(1, |c| c.direction);
                Some(Choice { items: [1, -1, 0].map(Into::into).to_vec(), now: now.into() })
            }
            ["comp", "beatsnap"] => texts(&K::BEAT_SNAPS.iter().map(|b| b.0).collect::<Vec<_>>(), &comp.beat_snap),
            ["xf", "curve"] => texts(K::XF_CURVES, &comp.crossfader.curve),
            _ => None,
        }
    }

    /// The items of a control that is one of several things.
    pub fn items(&self, t: &str) -> Option<Vec<Value>> {
        self.choice(t).map(|c| c.items)
    }

    fn choose(&mut self, t: &str, item: &Value) {
        let p: Vec<&str> = t.split(':').collect();
        let text = item.as_str().unwrap_or("").to_string();
        let place = item.as_u64().map(|v| v as usize);
        match p[..] {
            ["layer", l, what] => {
                let l = digits(l).unwrap_or(0);
                match (what, place) {
                    ("blend", _) => self.comp.layers[l].blend = text,
                    ("autopilot", _) => self.comp.layers[l].autopilot = text,
                    ("autosize", _) => self.comp.layers[l].auto_size = text,
                    ("clipselect", Some(c)) => self.trigger_cell(l, c),
                    _ => {}
                }
            }
            ["column", _] => {
                if let Some(c) = place {
                    M::trigger_column(&self.comp, &mut self.rt, c);
                }
            }
            ["deck", _] => self.comp.deck = place.unwrap_or(self.comp.deck),
            ["dir"] => self.set_directions(item.as_i64().unwrap_or(1) as i32),
            ["comp", _] => self.comp.beat_snap = text,
            ["xf", _] => self.comp.crossfader.curve = text,
            _ => {}
        }
    }

    /// The field behind a layer or group fader.
    fn fader(&mut self, t: &str) -> Option<&mut f64> {
        let p: Vec<&str> = t.split(':').collect();
        let i = digits(p.get(1)?)?;
        match (p[0], *p.get(2).unwrap_or(&"")) {
            ("layer", what) => {
                let l = self.comp.layers.get_mut(i)?;
                match what {
                    "opacity" => Some(&mut l.opacity),
                    "master" => Some(&mut l.master),
                    "volume" => Some(&mut l.volume),
                    _ => None,
                }
            }
            ("group", what) => {
                let g = self.comp.groups.get_mut(i)?;
                match what {
                    "opacity" => Some(&mut g.opacity),
                    "master" => Some(&mut g.master),
                    _ => None,
                }
            }
            ("dash", _) => self.comp.dashboard.get_mut(i).map(|d| &mut d.value),
            _ => None,
        }
    }

    /// The switch behind an on/off target.
    fn switch(&mut self, t: &str) -> Option<&mut bool> {
        let p: Vec<&str> = t.split(':').collect();
        let i = p.get(1).and_then(|i| digits(i));
        match (p[0], *p.get(2).unwrap_or(&"")) {
            ("layer", "bypass") => self.comp.layers.get_mut(i?).map(|l| &mut l.bypass),
            ("layer", "solo") => self.comp.layers.get_mut(i?).map(|l| &mut l.solo),
            ("group", "bypass") => self.comp.groups.get_mut(i?).map(|g| &mut g.bypass),
            ("group", "solo") => self.comp.groups.get_mut(i?).map(|g| &mut g.solo),
            ("comp", _) if t == "comp:bypass" => Some(&mut self.comp.bypass),
            ("tempo", _) if t == "tempo:pause" => Some(&mut self.rt.paused),
            _ => None,
        }
    }

    /// Is this button on?
    pub fn is_on(&mut self, t: &str) -> bool {
        self.switch(t).is_some_and(|v| *v)
    }

    /// The current value 0..1 of a slider target.
    pub fn read(&mut self, t: &str) -> f64 {
        let c = &self.comp;
        match t {
            "clipsel:x" => self.selected_clip().map_or(0.5, |clip| 0.5 + clip.transform.x / span(c, "x")),
            "clipsel:y" => self.selected_clip().map_or(0.5, |clip| 0.5 + clip.transform.y / span(c, "y")),
            "comp:master" => c.master,
            "comp:speed" => c.speed / K::MASTER_SPEED_MAX,
            "xf:phase" => (c.crossfader.phase - K::XF_MIN) / (K::XF_MAX - K::XF_MIN),
            "tempo:bpm" => (c.tempo.bpm - K::TEMPO_MIN) / (K::TEMPO_MAX - K::TEMPO_MIN),
            _ => self.fader(t).map_or(0.0, |v| *v),
        }
    }

    /// Set a slider target to a value 0..1.
    fn set(&mut self, t: &str, value: f64) {
        let value = value.clamp(0.0, 1.0);
        match t {
            "clipsel:x" | "clipsel:y" => {
                let axis = &t[8..];
                let to = (value - 0.5) * span(&self.comp, axis);
                let Selection::Clip(l, c) = self.sel else { return };
                if let Some(clip) = M::slot_at(&self.comp, self.comp.deck, l, c).and_then(|s| s.get_mut(&mut self.comp)) {
                    *(if axis == "x" { &mut clip.transform.x } else { &mut clip.transform.y }) = to;
                }
            }
            "comp:master" => self.comp.master = value,
            "comp:speed" => self.comp.speed = value * K::MASTER_SPEED_MAX,
            "xf:phase" => self.comp.crossfader.phase = K::XF_MIN + value * (K::XF_MAX - K::XF_MIN),
            "tempo:bpm" => self.comp.tempo.bpm = M::clamp_bpm(K::TEMPO_MIN + value * (K::TEMPO_MAX - K::TEMPO_MIN)),
            _ => {
                if let Some(v) = self.fader(t) {
                    *v = value;
                }
            }
        }
    }

    /// Run a target: faders take the value, buttons the press or release. `now` in seconds, for tap tempo.
    pub fn perform(&mut self, t: &str, ev: Event, now: f64) {
        if is_fader(t) {
            return self.set(t, ev.value);
        }
        let on = ev.pressed;
        if let Some(switch) = self.switch(t) {
            *switch ^= on;
            return;
        }
        let Session { comp, rt, .. } = self;
        let p: Vec<&str> = t.split(':').collect();
        let n = |i: usize| p.get(i).and_then(|s| digits(s));
        // releases only matter for clips, the crossfader sides and the nudge buttons
        match (p[0], *p.get(1).unwrap_or(&"")) {
            ("clip", _) => {
                if let (Some(l), Some(c)) = (n(1), n(2)) {
                    self.cell(l, c, on);
                }
                return;
            }
            ("layer", _) if p.get(2) == Some(&"clip") => {
                if let (Some(l), Some(c)) = (n(1), n(3)) {
                    self.cell(l, c, on);
                }
                return;
            }
            ("xf", side @ ("a" | "b")) => {
                return if on { M::xf_press(comp, rt, if side == "a" { K::XF_MIN } else { K::XF_MAX }) } else { M::xf_release(comp, rt) };
            }
            ("tempo", way @ ("pull" | "push")) => {
                rt.nudge = if !on { 0.0 } else if way == "pull" { -1.0 } else { 1.0 };
                return;
            }
            _ if !on => return,
            _ => {}
        }
        match (p[0], p.get(1).copied().unwrap_or("")) {
            ("column", "next") => M::step_column(comp, rt, 1),
            ("column", "prev") => M::step_column(comp, rt, -1),
            ("column", _) => {
                if let Some(c) = n(1).filter(|c| *c < comp.columns.len()) {
                    M::trigger_column(comp, rt, c);
                }
            }
            ("layer", _) => {
                let Some(l) = n(1).filter(|l| *l < comp.layers.len()) else { return };
                match p.get(2).copied().unwrap_or("") {
                    "select" => self.select(Selection::Layer(l)),
                    "next" => M::step_layer_clip(comp, rt, l, 1),
                    "prev" => M::step_layer_clip(comp, rt, l, -1),
                    "clear" => M::clear_layer(comp, rt, l),
                    _ => {}
                }
            }
            ("group", _) => {
                let Some(id) = n(1).and_then(|i| comp.groups.get(i)).map(|g| g.id.clone()) else { return };
                match (p.get(2).copied().unwrap_or(""), n(3)) {
                    ("column", Some(c)) => M::trigger_group_column(comp, rt, &id, c),
                    ("clear", _) => M::clear_group(comp, rt, &id),
                    _ => {}
                }
            }
            ("comp", "clear") => (0..comp.layers.len()).for_each(|l| M::clear_layer(comp, rt, l)),
            ("tempo", "tap") => M::tap(comp, rt, now),
            ("tempo", "resync") => rt.beat = 0.0,
            ("tempo", "double") => comp.tempo.bpm = M::clamp_bpm(comp.tempo.bpm * 2.0),
            ("tempo", "half") => comp.tempo.bpm = M::clamp_bpm(comp.tempo.bpm / 2.0),
            ("deck", way) => {
                let decks = comp.decks.len();
                comp.deck = match way {
                    "next" => (comp.deck + 1) % decks,
                    "prev" => (comp.deck + decks - 1) % decks,
                    _ => n(1).filter(|d| *d < decks).unwrap_or(comp.deck),
                };
            }
            _ => {}
        }
    }

    // ---------- bindings ----------
    /// Shortcut Target: what a binding acts on right now. By position (default) uses the stored places, "selected"
    /// the selected clip or layer, "this" follows the clip or layer it was made for wherever it has moved (None
    /// when it is gone).
    pub fn resolve(&self, b: &Binding) -> Option<String> {
        let p: Vec<&str> = b.target.split(':').collect();
        let on_layer = |l: usize| format!("layer:{l}:{}", p[2..].join(":"));
        match (b.scope(), p[0], &b.follows) {
            ("selected", "clip", _) => match self.sel {
                Selection::Clip(l, c) => Some(format!("clip:{l}:{c}")),
                _ => None,
            },
            ("selected", "layer", _) => Some(on_layer(self.sel.layer())),
            ("this", "clip", Some(id)) => M::find_clip(&self.comp, id).filter(|at| at.0 == self.comp.deck).map(|(_, l, c)| format!("clip:{l}:{c}")),
            ("this", "layer", Some(id)) => self.comp.layers.iter().position(|l| l.id == *id).map(on_layer),
            _ => Some(b.target.clone()),
        }
    }

    /// What a "this" binding should remember about its target: the id of the clip or layer.
    pub fn follow(&self, target: &str) -> Option<String> {
        let p: Vec<&str> = target.split(':').collect();
        let n = |i: usize| p.get(i).and_then(|s| digits(s));
        match p[0] {
            "clip" => clip_at(&self.comp, self.comp.deck, n(1)?, n(2)?).map(|c| c.id.clone()),
            "layer" => self.comp.layers.get(n(1)?).map(|l| l.id.clone()),
            _ => None,
        }
    }

    /// Apply one binding to an input. For a CC that should act as a button the caller has made it a press.
    fn apply(&mut self, b: &Binding, ev: Event, now: f64) {
        let Some(t) = self.resolve(b) else { return };
        if let Some(choice) = self.choice(&t) {
            return self.apply_choice(b, &t, choice, ev);
        }
        if is_fader(&t) {
            return self.apply_fader(b, t, ev);
        }
        // "All buttons can be set to Piano mode: on for as long as you hold the key down"; Invert turns that around
        if b.piano {
            if let Some(switch) = self.switch(&t) {
                *switch = ev.pressed != b.invert;
                return;
            }
        }
        self.perform(&t, ev, now);
    }

    fn apply_choice(&mut self, b: &Binding, t: &str, Choice { items, now }: Choice, ev: Event) {
        let n = items.len();
        if n == 0 {
            return;
        }
        if ev.continuous {
            return self.choose(t, &items[((ev.value * n as f64) as usize).min(n - 1)]);
        }
        let key = format!("{}>{t}", b.src);
        if !ev.pressed {
            if let Some(back) = self.held.piano_back.remove(&key).filter(|_| b.piano) {
                self.choose(t, &back);
            }
            return;
        }
        let at = items.iter().position(|i| *i == now);
        if b.piano {
            self.held.piano_back.insert(key, now);
        }
        let to = match b.item.as_ref().map_or(Some("next"), Value::as_str) {
            Some("next") => at.map_or(0, |i| (i + 1) % n),
            // with nothing on yet, one step back from "before the first" is the last but one, as it always was
            Some("prev") => at.map_or((2 * n - 2) % n, |i| (i + n - 1) % n),
            Some("random") => self.rt.rng.below(n),
            _ => match items.iter().position(|i| Some(i) == b.item.as_ref()) {
                Some(i) => i,
                None => return,
            },
        };
        self.choose(t, &items[to]);
    }

    fn apply_fader(&mut self, b: &Binding, t: String, ev: Event) {
        let (lo, hi) = b.range();
        if ev.continuous {
            if !b.is("Relative") && !b.is("Fake Relative") {
                return self.set(&t, lo + (hi - lo) * if b.invert { 1.0 - ev.value } else { ev.value });
            }
            let mut d = if b.is("Relative") {
                if ev.raw < 64.0 { ev.raw } else { ev.raw - 128.0 }
            } else {
                // a knob with end stops pretending to be endless: at the stops it keeps counting
                let moved = ev.raw - self.held.last_raw.insert(b.src.clone(), ev.raw).unwrap_or(ev.raw);
                match moved {
                    0.0 if ev.raw >= 127.0 => 1.0,
                    0.0 if ev.raw <= 0.0 => -1.0,
                    _ => moved,
                }
            };
            if b.invert {
                d = -d;
            }
            let mut v = self.read(&t) + (d / b.steps.filter(|s| *s != 0.0).unwrap_or(127.0)) * (hi - lo);
            if b.looping {
                v = lo + (v - lo).rem_euclid(hi - lo);
            }
            return self.set(&t, v.min(hi).max(lo));
        }
        // a button on a slider: Toggle (with Piano / Invert), Value, Velocity, Mouse
        let down = ev.pressed;
        match b.mode.as_deref() {
            Some("Velocity") => self.set(&t, if down { lo + (hi - lo) * ev.value } else { lo }),
            Some("Value") if down => self.set(&t, if b.invert { lo } else { hi }),
            Some("Value") => {}
            Some("Mouse") => {
                self.held.mouse.retain(|m| m.0 != *b);
                if down {
                    self.held.mouse.push((b.clone(), t));
                }
            }
            _ if b.piano => self.set(&t, if down != b.invert { hi } else { lo }),
            _ if down => {
                let now = self.read(&t);
                self.set(&t, if (now - hi).abs() < (now - lo).abs() { lo } else { hi });
            }
            _ => {}
        }
    }

    /// Mouse mode: while the key is held, the mouse position sets the parameter. x, y = 0..1 across the window.
    pub fn mouse_moved(&mut self, x: f64, y: f64) {
        for (b, t) in self.held.mouse.clone() {
            let (lo, hi) = b.range();
            let at = if b.axis.as_deref() == Some("Vertical") { 1.0 - y } else { x };
            self.set(&t, lo + (hi - lo) * at);
        }
    }

    /// Send an input to all bindings of its source. Were there any?
    pub fn dispatch(&mut self, kind: Kind, src: &str, ev: Event, now: f64) -> bool {
        let list: Vec<Binding> = self.settings.shortcuts.of(kind).iter().filter(|b| b.src == src).cloned().collect();
        // "You can assign as many items to the same key as you like. Resolume will cycle to the next assigned item."
        let mut groups: Vec<(Option<String>, Vec<&Binding>)> = Vec::new();
        for b in &list {
            let Some(t) = self.resolve(b) else { continue };
            let one_item = b.item.as_ref().is_some_and(|i| !ITEMS.iter().any(|x| *i == x.0));
            let cycle = (one_item && self.choice(&t).is_some()).then_some(t);
            match groups.iter_mut().find(|g| cycle.is_some() && g.0 == cycle) {
                Some(g) => g.1.push(b),
                None => groups.push((cycle, vec![b])),
            }
        }
        for (cycle, bs) in groups {
            let mut b = bs[0];
            let mut ev = ev;
            if ev.continuous {
                let Some(t) = self.resolve(b) else { continue };
                if b.is("Button") || !(is_fader(&t) || self.choice(&t).is_some()) {
                    // a knob or fader on a button acts once each time it crosses the middle, not on every message
                    let was = self.held.cc_down.insert(format!("{src}{t}"), ev.pressed).unwrap_or(false);
                    if was == ev.pressed {
                        continue;
                    }
                    ev.continuous = false;
                }
            }
            if let Some(t) = cycle.filter(|_| bs.len() > 1) {
                if !ev.pressed {
                    continue;
                }
                let i = self.held.cycle.entry(format!("{src}{t}")).and_modify(|i| *i += 1).or_insert(0);
                *i %= bs.len();
                b = bs[*i];
            }
            self.apply(b, ev, now);
        }
        !list.is_empty()
    }

    /// The shortcut names on every target (shown while learning). A shortcut for the selected layer is shown on the
    /// layer that is selected now, as Arena does.
    pub fn labels(&self, kinds: &[Kind]) -> HashMap<String, String> {
        let mut out: HashMap<String, String> = HashMap::new();
        for b in kinds.iter().flat_map(|k| self.settings.shortcuts.of(*k)) {
            let mut shown = b.target.clone();
            let p: Vec<&str> = b.target.split(':').collect();
            if p[0] == "layer" && p.len() > 2 {
                let l = if b.scope() == "selected" { self.sel.layer().to_string() } else { p[1].into() };
                shown = if p[2] == "clip" { format!("clip:{l}:{}", p[3..].join(":")) } else { format!("layer:{l}:{}", p[2..].join(":")) };
            }
            let label = source_label(&b.src);
            out.entry(shown).and_modify(|s| *s += &format!(" · {label}")).or_insert(label);
        }
        out
    }

    // ---------- learning ----------
    pub fn start_learning(&mut self, kind: Kind) {
        self.learn = Learn { kind: Some(kind), ..Learn::default() };
        self.status = format!("{} shortcuts: click a control. ⌫ removes, Esc finishes.", kind.label());
    }

    pub fn stop_learning(&mut self) {
        self.learn = Learn::default();
        self.status = "Shortcut editing finished.".into();
    }

    /// While learning, a click picks the control instead of using it.
    pub fn learn_target(&mut self, target: &str) {
        if let Some(kind) = self.learn.kind {
            self.status = format!("{}: {}", target_label(target, &self.comp), kind.prompt());
            (self.learn.target, self.learn.again) = (Some(target.into()), None);
        }
    }

    fn assign(&mut self, src: &str) {
        let (Some(kind), Some(target)) = (self.learn.kind, &self.learn.target) else { return };
        let list = self.settings.shortcuts.of_mut(kind);
        // the same source on the same control again changes nothing; other controls keep their own bindings
        if let Some(b) = self.learn.again.take().and_then(|i| list.get_mut(i)) {
            b.src = src.into();
        } else if !list.iter().any(|b| b.src == src && b.target == *target) {
            list.push(Binding::new(src, target));
        }
        self.status = format!("{} → {}", source_label(src), target_label(target, &self.comp));
    }

    fn remove_learned(&mut self) {
        let (Some(kind), Some(target)) = (self.learn.kind, &self.learn.target) else { return };
        self.settings.shortcuts.of_mut(kind).retain(|b| b.target != *target);
        self.status = format!("Removed the {} shortcuts of {}.", kind.label(), target_label(target, &self.comp));
    }

    // ---------- input ----------
    /// A key went down or up: learn or play. Was the key used?
    pub fn on_key(&mut self, k: KeyPress, down: bool, now: f64) -> bool {
        let src = format!("key:{}{}", if k.shift { "Shift+" } else { "" }, k.code);
        if let Some(kind) = self.learn.kind {
            match k.code {
                _ if !down => {}
                "Escape" => self.stop_learning(),
                "Backspace" | "Delete" => self.remove_learned(),
                _ if kind == Kind::Key && !k.command && !k.code.starts_with("Shift") => self.assign(&src),
                _ => {}
            }
            return true;
        }
        if !down {
            // the release goes to whatever the press went to, even if Shift was let go first
            let Some(was) = self.held.keys.remove(k.code) else { return false };
            self.dispatch(Kind::Key, &was, Event::press(false), now);
            return true;
        }
        if k.command || k.alt || !self.settings.shortcuts.key.iter().any(|b| b.src == src) {
            return false;
        }
        if !self.held.keys.contains_key(k.code) {
            self.held.keys.insert(k.code.into(), src.clone());
            self.dispatch(Kind::Key, &src, Event::press(true), now);
        }
        true // also for a repeat of a key that is held
    }

    /// The window can't see the keys any more: let go of those that are down.
    pub fn release_keys(&mut self, now: f64) {
        for src in std::mem::take(&mut self.held.keys).into_values() {
            self.dispatch(Kind::Key, &src, Event::press(false), now);
        }
    }

    pub fn on_midi(&mut self, bytes: &[u8], now: f64) {
        let Some(first) = bytes.first() else { return };
        if *first >= 0xf8 {
            return self.on_midi_clock(*first, now);
        }
        let Some((src, ev)) = parse_midi(bytes) else { return };
        if self.learn.kind != Some(Kind::Midi) {
            self.dispatch(Kind::Midi, &src, ev, now);
        } else if ev.pressed || ev.continuous {
            self.assign(&src);
        }
    }

    /// MIDI Clock (Preferences > MIDI): 24 ticks a beat set the BPM; Start and Stop follow the master.
    fn on_midi_clock(&mut self, status: u8, now: f64) {
        if !self.settings.midi.clock {
            return;
        }
        match status {
            0xfa | 0xfb => {
                self.held.ticks.clear();
                self.rt.paused = false;
                if status == 0xfa {
                    self.rt.beat = 0.0;
                }
            }
            0xfc if matches!(&*self.settings.midi.clock_stop, "" | "Start/Stop") => self.rt.paused = true,
            0xf8 => {
                let ticks = &mut self.held.ticks;
                ticks.push(now);
                if ticks.len() > 49 {
                    ticks.remove(0);
                }
                if ticks.len() >= 25 {
                    let tick = (now - ticks[0]) / (ticks.len() - 1) as f64;
                    self.comp.tempo.bpm = M::clamp_bpm(round((60.0 / (tick * 24.0)) * 10.0) / 10.0);
                }
            }
            _ => {}
        }
    }

    /// DMX input (Art-Net): a channel (0..511) changed to a value.
    pub fn on_dmx(&mut self, channel: usize, value: u8, now: f64) {
        let src = format!("dmx:{channel}");
        if self.learn.kind == Some(Kind::Dmx) {
            return self.assign(&src);
        }
        let v = f64::from(value);
        self.dispatch(Kind::Dmx, &src, Event { value: v / 255.0, pressed: value >= 128, continuous: true, raw: round(v / 2.0) }, now);
    }

    /// OSC input for learned addresses (Arena's own addresses go through oscmap.rs). `continuous`: the first
    /// argument is a number with decimals. Was the message used?
    pub fn on_osc(&mut self, address: &str, value: f64, continuous: bool, now: f64) -> bool {
        let src = format!("osc:{address}");
        if self.learn.kind == Some(Kind::Osc) {
            self.assign(&src);
            return true;
        }
        let value = value.clamp(0.0, 1.0);
        self.dispatch(Kind::Osc, &src, Event { value, pressed: value > 0.0, continuous, raw: round(value * 127.0) }, now)
    }

    // ---------- pad lights ----------
    /// Pad lights that changed, as MIDI messages. Arena's APC preset sends each clip's state back on its OutputPath
    /// with NamedValues Empty 0, Disconnected 0.25, Previewing 0.5, Connected 0.75, Connected & previewing 1, and
    /// the Velocity translation turns those into note velocities (value × 127).
    pub fn pad_lights(&mut self) -> Vec<[u8; 3]> {
        let mut out = Vec::new();
        for i in 0..self.settings.shortcuts.midi.len() {
            let b = &self.settings.shortcuts.midi[i];
            let Some([ch, note]) = fits("midi:n:#:#", &b.src, ':').and_then(|n| <[usize; 2]>::try_from(n).ok()) else { continue };
            let Some(t) = self.resolve(b) else { continue };
            let src = b.src.clone();
            let light = if let Some(at) = fits("clip:#:#", &t, ':') {
                self.clip_light(at[0], at[1])
            } else if t.starts_with("column:") {
                let col = fits("column:#", &t, ':').map(|n| n[0]);
                f64::from(u8::from(col.is_some() && M::current_column(&self.comp, &self.rt) == col))
            } else if let Some(on) = self.switch(&t) {
                f64::from(u8::from(*on))
            } else {
                continue;
            };
            let velocity = round(light * 127.0) as u8;
            if self.held.lights.insert(src, velocity) != Some(velocity) {
                out.push([0x90 | ch as u8, note as u8, velocity]);
            }
        }
        out
    }

    /// Send all lights again.
    pub fn forget_lights(&mut self) {
        self.held.lights.clear();
    }

    fn clip_light(&self, layer: usize, col: usize) -> f64 {
        if clip_at(&self.comp, self.comp.deck, layer, col).is_none() {
            return 0.0;
        }
        let connected = M::playing_layer(&self.rt, self.comp.deck, layer, col).is_some();
        // a pad shows 'previewing' for the clip in the Preview Monitor
        let previewing = *self.preview.as_ref().unwrap_or(&self.sel) == Selection::Clip(layer, col);
        match (connected, previewing) {
            (false, false) => 0.25,
            (false, true) => 0.5,
            (true, false) => 0.75,
            (true, true) => 1.0,
        }
    }
}

#[cfg(test)]
#[path = "shortcuts_tests.rs"]
mod tests;
