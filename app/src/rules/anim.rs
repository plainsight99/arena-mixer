//! Parameter animation (manual: Parameter Animation, Envelopes, Dashboard).
//! Any numeric parameter of the composition, a group, a layer, a clip or an effect can carry an animation in
//! `anims[key]`. Every frame the animated values are written into the show before drawing and put back
//! afterwards, so what is saved (and compared for "unsaved changes") is always the resting value.
use super::digits;
use super::envelope::{phase_for, preset, Driver, Envelope};
use super::model::{group_of, slot_at, Playing, Runtime, Slot};
use super::types::{Anims, Clip, Comp, Dial, Effect, Group, Layer};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;

pub const MODES: &[(&str, &str)] = &[("timeline", "Timeline"), ("bpm", "BPM Sync"), ("clip", "Clip Position"), ("audio", "Audio Analysis"), ("dashboard", "Dashboard")];
pub const PLAY_MODES: &[(&str, &str)] = &[("loop", "Loop"), ("bounce", "Ping Pong"), ("once", "Play Once"), ("random", "Random")];
pub const BANDS: &[(&str, &str)] = &[("all", "All"), ("low", "Low"), ("mid", "Mid"), ("high", "High")];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Anim {
    pub mode: String,
    pub min: f64,
    pub max: f64,
    pub beats: f64,
    pub duration: f64,
    pub direction: i32,
    pub play_mode: String,
    pub env: Envelope,
    /// The dial of the dashboard, and whose dashboard it is (None: the composition's).
    pub link: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dash_id: Option<String>,
    pub band: String,
    pub gain: f64,
    /// Seconds an audio level takes to fall from 1 to 0.
    pub fall: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed: Option<i32>,
    /// Audio follower: the level this animation is holding while it falls.
    #[serde(skip)]
    pub(super) held: f64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Anim {
    fn default() -> Self {
        Anim {
            mode: "bpm".into(),
            min: 0.0,
            max: 1.0,
            beats: 4.0,
            duration: 4.0,
            direction: 1,
            play_mode: "loop".into(),
            env: Envelope::default(),
            link: 0,
            dash_id: None,
            band: "all".into(),
            gain: 1.0,
            fall: 0.3,
            seed: None,
            held: 0.0,
            extra: Map::new(),
        }
    }
}

/// Audio levels 0..1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Levels {
    pub all: f64,
    pub low: f64,
    pub mid: f64,
    pub high: f64,
}

impl Levels {
    fn band(&self, name: &str) -> f64 {
        match name {
            "low" => self.low,
            "mid" => self.mid,
            "high" => self.high,
            _ => self.all,
        }
    }

    /// From a byte spectrum of 256 bands or more (1024-point FFT).
    pub fn from_spectrum(bins: &[u8]) -> Self {
        let avg = |a: usize, b: usize| bins[a..b].iter().map(|v| f64::from(*v)).sum::<f64>() / ((b - a) as f64 * 255.0);
        Levels { low: avg(1, 6), mid: avg(6, 43), high: avg(43, 256), all: avg(1, 256) }
    }
}

type Dashes = HashMap<String, Vec<f64>>;

/// The moment an animation is asked for its value.
#[derive(Clone, Copy, Default)]
pub struct Moment<'a> {
    pub beat: f64,
    pub time: f64,
    pub pos: f64,
    pub dt: f64,
    pub audio: Levels,
    /// The dials by the id of their owner, and the owner to use when an animation names an unknown one.
    dashes: Option<&'a Dashes>,
    dash: Option<&'a str>,
}

impl Moment<'_> {
    pub fn at(time: f64, beat: f64, pos: f64) -> Self {
        Moment { time, beat, pos, ..Moment::default() }
    }
}

pub const COMP: &str = "comp";

impl Anim {
    pub fn new(min: f64, max: f64) -> Self {
        Anim { min, max, ..Self::default() }
    }

    /// The value now.
    pub fn value(&mut self, now: &Moment) -> f64 {
        if self.mode == "audio" {
            let raw = (now.audio.band(&self.band) * self.gain).min(1.0);
            self.held = raw.max(self.held - now.dt / self.fall.max(0.01));
        }
        let dials = now.dashes.and_then(|d| d.get(self.dash_id.as_deref().unwrap_or(COMP)).or_else(|| d.get(now.dash.unwrap_or(COMP))));
        let or4 = |v: f64| if v == 0.0 { 4.0 } else { v };
        let phase = phase_for(&self.mode, &Driver {
            time: now.time,
            duration: or4(self.duration),
            beat: now.beat,
            beats: or4(self.beats),
            clip_pos: now.pos,
            level: self.held,
            dial: dials.and_then(|d| d.get(self.link)).copied().unwrap_or(0.0),
            direction: self.direction,
            play_mode: &self.play_mode,
            seed: self.seed.unwrap_or(0),
        });
        self.min + (self.max - self.min) * self.env.eval(phase)
    }
}

/// A number somewhere in the show: a field of its own, or a value kept as JSON (sources, unknown fields).
pub enum Number<'a> {
    Field(&'a mut f64),
    Json(&'a mut Value),
}

impl Number<'_> {
    pub fn get(&self) -> Option<f64> {
        match self {
            Number::Field(v) => Some(**v),
            Number::Json(v) => v.as_f64(),
        }
    }
    pub fn set(&mut self, to: f64) {
        match self {
            Number::Field(v) => **v = to,
            Number::Json(v) => **v = to.into(),
        }
    }
}

/// Something whose parameters can be animated. Keys: "opacity", "transform.x", or "v2" for an effect's third value.
pub trait Animated {
    fn anims(&mut self) -> &mut Option<Anims>;
    fn number(&mut self, key: &str) -> Option<Number<'_>>;
}

fn json<'a>(m: &'a mut Map<String, Value>, key: &str) -> Option<Number<'a>> {
    m.get_mut(key).map(Number::Json)
}

/// The numbers of a type by key, and where to look for any other key.
macro_rules! animated {
    ($t:ty { $($name:literal => $($field:ident).+),* $(,)? } else |$o:ident, $key:ident| $other:expr) => {
        impl Animated for $t {
            fn anims(&mut self) -> &mut Option<Anims> {
                &mut self.anims
            }
            fn number(&mut self, $key: &str) -> Option<Number<'_>> {
                match $key {
                    $($name => Some(Number::Field(&mut self.$($field).+)),)*
                    _ => {
                        let $o = self;
                        $other
                    }
                }
            }
        }
    };
}

animated!(Comp {
    "master" => master, "speed" => speed, "volume" => volume, "crossfader.phase" => crossfader.phase, "tempo.bpm" => tempo.bpm,
} else |c, key| json(&mut c.extra, key));

animated!(Group {
    "opacity" => opacity, "master" => master, "volume" => volume, "speed" => speed,
    "transform.x" => transform.x, "transform.y" => transform.y, "transform.scale" => transform.scale, "transform.rotation" => transform.rotation,
} else |g, key| json(&mut g.extra, key));

animated!(Layer {
    "opacity" => opacity, "master" => master, "volume" => volume, "width" => width, "height" => height, "transition.duration" => transition.duration,
    "transform.x" => transform.x, "transform.y" => transform.y, "transform.scale" => transform.scale, "transform.rotation" => transform.rotation,
} else |l, key| json(&mut l.extra, key));

animated!(Clip {
    "speed" => speed, "volume" => volume, "beats" => beats, "duration" => duration, "inPoint" => in_point, "outPoint" => out_point,
    "transform.x" => transform.x, "transform.y" => transform.y, "transform.scale" => transform.scale, "transform.rotation" => transform.rotation,
    "transform.opacity" => transform.opacity, "audio.pan" => audio.pan, "video.width" => video.width, "video.height" => video.height,
} else |c, key| match key.strip_prefix("source.") {
    Some(k) => json(&mut c.source.0, k),
    None => json(&mut c.extra, key),
});

animated!(Effect {
    "mix" => mix,
} else |e, key| match key.strip_prefix('v').and_then(digits) {
    Some(i) => e.values.get_mut(i).map(Number::Field),
    None => json(&mut e.extra, key),
});

/// Who an animated value belongs to, by its place in the show.
#[derive(Clone, Copy, Debug)]
enum Owner {
    Comp,
    Group(usize),
    Layer(usize),
    Clip(Slot),
}

/// A value that was replaced by its animation, to be put back.
#[derive(Clone, Debug)]
pub struct Touched {
    owner: Owner,
    effect: Option<usize>,
    key: String,
    rest: Rest,
}

#[derive(Clone, Debug)]
enum Rest {
    Field(f64),
    Json(Value),
}

impl Owner {
    fn find(self, comp: &mut Comp, effect: Option<usize>) -> Option<&mut dyn Animated> {
        fn pick<'a, T: Animated>(o: &'a mut T, fx: impl FnOnce(&'a mut T) -> &'a mut Vec<Effect>, i: Option<usize>) -> Option<&'a mut dyn Animated> {
            match i {
                None => Some(o),
                Some(i) => fx(o).get_mut(i).map(|e| e as &mut dyn Animated),
            }
        }
        match self {
            Owner::Comp => pick(comp, |c| &mut c.effects, effect),
            Owner::Group(i) => pick(comp.groups.get_mut(i)?, |g| &mut g.effects, effect),
            Owner::Layer(i) => pick(comp.layers.get_mut(i)?, |l| &mut l.effects, effect),
            Owner::Clip(s) => pick(s.get_mut(comp)?, |c| &mut c.effects, effect),
        }
    }

    /// The id of what is animated: the effect, or else the owner.
    fn id(self, comp: &Comp, effect: Option<usize>) -> Option<&str> {
        let (id, fx) = match self {
            Owner::Comp => (COMP, &comp.effects),
            Owner::Group(i) => comp.groups.get(i).map(|g| (&*g.id, &g.effects))?,
            Owner::Layer(i) => comp.layers.get(i).map(|l| (&*l.id, &l.effects))?,
            Owner::Clip(s) => s.get(comp).map(|c| (&*c.id, &c.effects))?,
        };
        effect.map_or(Some(id), |i| fx.get(i).map(|e| &*e.id))
    }

    fn effects(self, comp: &Comp) -> usize {
        match self {
            Owner::Comp => comp.effects.len(),
            Owner::Group(i) => comp.groups[i].effects.len(),
            Owner::Layer(i) => comp.layers[i].effects.len(),
            Owner::Clip(s) => s.get(comp).map_or(0, |c| c.effects.len()),
        }
    }
}

/// Animate one owner and its effects.
fn run(comp: &mut Comp, touched: &mut Vec<Touched>, owner: Owner, now: &Moment) {
    for effect in std::iter::once(None).chain((0..owner.effects(comp)).map(Some)) {
        let Some(o) = owner.find(comp, effect) else { continue };
        let Some(mut anims) = o.anims().take() else { continue };
        for (key, a) in &mut anims {
            let Some(mut n) = o.number(key) else { continue };
            if n.get().is_none() {
                continue;
            }
            let rest = match &n {
                Number::Field(v) => Rest::Field(**v),
                Number::Json(v) => Rest::Json((*v).clone()),
            };
            n.set(a.value(now));
            touched.push(Touched { owner, effect, key: key.clone(), rest });
        }
        *o.anims() = Some(anims);
    }
}

fn dials(d: &[Dial]) -> Vec<f64> {
    d.iter().map(|d| d.value).collect()
}

/// Write every animated value into the show. Clips are only animated while they play, or are shown in the
/// Preview Monitor (`preview`: the clip and its position). Call `restore` after drawing.
pub fn apply(comp: &mut Comp, rt: &mut Runtime, audio: Levels, dt: f64, preview: Option<(Slot, f64)>) {
    let mut touched = Vec::new();
    // every dashboard by the id of what it belongs to
    let mut dashes = Dashes::from([(COMP.to_string(), dials(&comp.dashboard))]);
    let own = comp.groups.iter().map(|g| (&g.id, &g.dashboard)).chain(comp.layers.iter().map(|l| (&l.id, &l.dashboard)));
    dashes.extend(own.filter_map(|(id, d)| Some((id.clone(), dials(d.as_ref()?)))));
    let base = Moment { beat: rt.beat, time: rt.clock, pos: 0.0, dt, audio, dashes: None, dash: None };

    run(comp, &mut touched, Owner::Comp, &Moment { dashes: Some(&dashes), ..base });
    for i in 0..comp.groups.len() {
        let id = comp.groups[i].id.clone();
        let dash = comp.groups[i].dashboard.is_some().then_some(&*id);
        run(comp, &mut touched, Owner::Group(i), &Moment { dashes: Some(&dashes), dash, ..base });
    }
    let mut seen: Vec<Slot> = Vec::new();
    let mut run_clip = |comp: &mut Comp, touched: &mut Vec<Touched>, slot: Slot, dash: Option<&str>, pos: f64, time: f64| {
        let Some(clip) = slot.get(comp).filter(|_| !seen.contains(&slot)) else { return };
        seen.push(slot);
        let id = clip.id.clone();
        let own = clip.dashboard.as_ref().map(|d| dials(d));
        let dash = if own.is_some() { Some(&*id) } else { dash };
        dashes.extend(own.map(|d| (id.clone(), d)));
        run(comp, touched, Owner::Clip(slot), &Moment { dashes: Some(&dashes), dash, pos, time, ..base });
    };
    for li in 0..comp.layers.len() {
        let state = rt.layers.get(li);
        let at = |p: &Playing| (slot_at(comp, p.deck, p.row, p.col), p.pos, p.t);
        let playing = state.and_then(|s| s.playing.as_ref()).map(at);
        let leaving = state.and_then(|s| s.leaving.as_ref()).map(|l| at(&l.play));
        for (slot, pos, time) in [playing, leaving].into_iter().flatten() {
            if let Some(slot) = slot {
                run_clip(comp, &mut touched, slot, layer_dash(comp, li).as_deref(), pos, time);
            }
        }
    }
    if let Some((slot, pos)) = preview {
        run_clip(comp, &mut touched, slot, None, pos, base.time);
    }
    for li in 0..comp.layers.len() {
        let dash = layer_dash(comp, li);
        let pos = rt.layers.get(li).and_then(|s| s.playing.as_ref()).map_or(0.0, |p| p.pos);
        run(comp, &mut touched, Owner::Layer(li), &Moment { dashes: Some(&dashes), dash: dash.as_deref(), pos, ..base });
    }
    rt.animated = touched;
}

/// Whose dials a layer uses besides the composition's: its own, or those of its group.
fn layer_dash(comp: &Comp, li: usize) -> Option<String> {
    let lay = &comp.layers[li];
    let of_group = || group_of(comp, li).filter(|g| g.dashboard.is_some()).map(|g| g.id.clone());
    lay.dashboard.as_ref().map(|_| lay.id.clone()).or_else(of_group)
}

/// What `apply` has written, for comparing.
#[cfg(test)]
pub(super) fn animated(comp: &mut Comp, rt: &Runtime) -> Vec<(String, f64)> {
    let value = |t: &Touched| t.owner.find(comp, t.effect)?.number(&t.key)?.get();
    rt.animated.iter().map(|t| t.key.clone()).zip(rt.animated.iter().map(value).map(Option::unwrap)).collect()
}

/// Put the resting values back (after drawing).
pub fn restore(comp: &mut Comp, rt: &mut Runtime) {
    rt.moving.clear();
    for t in rt.animated.drain(..) {
        let value = t.owner.find(comp, t.effect).and_then(|o| o.number(&t.key)?.get());
        if let (Some(id), Some(v)) = (t.owner.id(comp, t.effect), value) {
            rt.moving.insert((id.to_string(), t.key.clone()), v);
        }
        let number = t.owner.find(comp, t.effect).and_then(|o| o.number(&t.key));
        match (number, t.rest) {
            (Some(Number::Field(v)), Rest::Field(rest)) => *v = rest,
            (Some(Number::Json(v)), Rest::Json(rest)) => *v = rest,
            _ => {}
        }
    }
}

/// Older files animated effect parameters with `effect.anim[i] = {type, beats, min, max, link}`.
pub(super) fn migrate_effect(e: &mut Value) {
    let Some(e) = e.as_object_mut() else { return };
    let Some(Value::Array(old)) = e.get("anim").cloned() else { return };
    e.remove("anim");
    for (i, a) in old.iter().enumerate() {
        let num = |k: &str| a.get(k).and_then(Value::as_f64);
        let kind = match a.get("type").and_then(Value::as_str) {
            Some("Off") => continue,
            _ if !a.is_object() => continue,
            k => k.unwrap_or(""),
        };
        let mut new = Anim { beats: num("beats").filter(|b| *b != 0.0).unwrap_or(4.0), ..Anim::new(num("min").unwrap_or(0.0), num("max").unwrap_or(1.0)) };
        match kind {
            "Sine" | "Square" => new.env = preset(kind),
            "Random" => new.play_mode = "random".into(),
            "Dashboard" => {
                new.mode = "dashboard".into();
                new.link = num("link").unwrap_or(0.0) as usize;
            }
            _ => {}
        }
        if let (Some(anims), Ok(new)) = (e.entry("anims").or_insert_with(|| Map::new().into()).as_object_mut(), serde_json::to_value(new)) {
            anims.insert(format!("v{i}"), new);
        }
    }
}
