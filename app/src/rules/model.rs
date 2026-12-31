//! The rules that move a show forward in time, and the edits to its structure (layers, columns, decks, groups).
use super::anim::{self, Touched};
use super::constants as K;
use super::types::{new_dashboard, Clip, Column, Comp, Deck, Defaults, Group, Layer, Persistent};
use super::{text, uid, Rng};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;

/// What a layer is playing. `row` is the layer the clip lives in, which differs with Clip Target.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Playing {
    pub deck: usize,
    pub col: usize,
    pub row: usize,
    pub clip_id: String,
    /// Place in the clip, 0..1.
    pub pos: f64,
    /// Seconds played, for generators.
    pub t: f64,
    pub dir: i32,
    pub loops: u32,
    /// The speed of the layer's group.
    pub gspeed: f64,
    pub loop_start: Option<f64>,
    /// Random play mode: how much of a loop has been played.
    pub played: f64,
    pub held: bool,
}

/// The clip a transition is leaving.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Leaving {
    #[serde(flatten)]
    pub play: Playing,
    pub progress: f64,
    /// The blend a Random transition picked.
    pub blend: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayerState {
    pub playing: Option<Playing>,
    pub leaving: Option<Leaving>,
    pub last_level: Option<f64>,
}

/// A trigger waiting for its beat. The clip id is what counts: layers, columns and decks can move before it fires.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    pub layer: usize,
    pub col: usize,
    pub deck: usize,
    pub at: f64,
    pub clip_id: String,
}

/// Where a clip was left, for "Play Mode Away".
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Memory {
    pub pos: f64,
    pub t: f64,
    pub at: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timecode {
    pub running: bool,
    pub time: f64,
}

/// The state of a running show. Not saved.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Runtime {
    pub beat: f64,
    pub paused: bool,
    pub nudge: f64,
    pub taps: Vec<f64>,
    pub layers: Vec<LayerState>,
    pub pending: Vec<Pending>,
    pub xf_fade: Option<f64>,
    pub xf_return: Option<f64>,
    pub clock: f64,
    pub memory: HashMap<String, Memory>,
    /// Auto Pilot's Bag: what is left to play, per layer (and "comp").
    pub bags: HashMap<String, Vec<usize>>,
    pub ap_timer: f64,
    pub active_layer: Option<usize>,
    #[serde(skip)]
    pub timecode: Option<Timecode>,
    /// The clock of the computer when it was last looked at for clips that start at a set moment.
    #[serde(skip)]
    pub wall: Option<chrono::NaiveDateTime>,
    #[serde(skip)]
    pub(super) animated: Vec<Touched>,
    /// What the animations made of their values in the last frame, by the id of the owner or effect and the key.
    #[serde(skip)]
    pub moving: HashMap<(String, String), f64>,
    #[serde(skip)]
    pub rng: Rng,
}

impl Runtime {
    pub fn new(comp: &Comp) -> Self {
        Runtime {
            beat: 0.0,
            paused: false,
            nudge: 0.0,
            taps: vec![],
            layers: vec![LayerState::default(); comp.layers.len()],
            pending: vec![],
            xf_fade: None,
            xf_return: None,
            clock: 0.0,
            memory: HashMap::new(),
            bags: HashMap::new(),
            ap_timer: 0.0,
            active_layer: None,
            timecode: None,
            wall: None,
            animated: vec![],
            moving: HashMap::new(),
            rng: Rng::from_time(),
        }
    }
}

/// The length of a clip's file in seconds, when it is known.
pub type Media<'a> = &'a dyn Fn(&Clip) -> Option<f64>;

/// Layer name with # replaced by its position in the stack (support/en/layers).
pub fn layer_name(comp: &Comp, i: usize) -> String {
    let n = (i + 1).to_string();
    comp.layers.get(i).map_or_else(|| format!("Layer {n}"), |l| l.name.replace('#', &n))
}

// ---------- slots ----------
/// Where a clip is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Persistent(usize),
    Deck(usize, usize, usize),
}

impl Slot {
    pub fn get(self, comp: &Comp) -> Option<&Clip> {
        match self {
            Slot::Persistent(i) => comp.persistent.get(i).map(|p| &p.clip),
            Slot::Deck(d, l, c) => comp.decks.get(d)?.clips.get(l)?.get(c)?.as_ref(),
        }
    }
    pub fn get_mut(self, comp: &mut Comp) -> Option<&mut Clip> {
        match self {
            Slot::Persistent(i) => comp.persistent.get_mut(i).map(|p| &mut p.clip),
            Slot::Deck(d, l, c) => comp.decks.get_mut(d)?.clips.get_mut(l)?.get_mut(c)?.as_mut(),
        }
    }
}

pub fn persistent_at(comp: &Comp, layer: usize, col: usize) -> Option<usize> {
    comp.persistent.iter().position(|p| p.layer == layer && p.col == col)
}

/// The place of the clip shown in a slot: a persistent clip covers the same slot in every deck (manual: Persistent Clips).
pub fn slot_at(comp: &Comp, deck: usize, layer: usize, col: usize) -> Option<Slot> {
    let slot = persistent_at(comp, layer, col).map_or(Slot::Deck(deck, layer, col), Slot::Persistent);
    slot.get(comp).map(|_| slot)
}

pub fn clip_at(comp: &Comp, deck: usize, layer: usize, col: usize) -> Option<&Clip> {
    slot_at(comp, deck, layer, col)?.get(comp)
}

/// The clip a layer is playing.
pub fn play_clip<'a>(comp: &'a Comp, p: &Playing) -> Option<&'a Clip> {
    clip_at(comp, p.deck, p.row, p.col)
}

/// The layer that is playing the clip of a slot.
pub fn playing_layer(rt: &Runtime, deck: usize, row: usize, col: usize) -> Option<usize> {
    rt.layers.iter().position(|l| l.playing.as_ref().is_some_and(|p| (p.deck, p.row, p.col) == (deck, row, col)))
}

/// Where a clip sits now: (deck, layer, column).
pub fn find_clip(comp: &Comp, id: &str) -> Option<(usize, usize, usize)> {
    if let Some(p) = comp.persistent.iter().find(|p| p.clip.id == id) {
        return Some((comp.deck, p.layer, p.col));
    }
    comp.decks.iter().enumerate().find_map(|(d, deck)| {
        deck.clips.iter().enumerate().find_map(|(l, row)| Some((d, l, row.iter().position(|c| c.as_ref().is_some_and(|c| c.id == id))?)))
    })
}

fn filled_columns(comp: &Comp, has: impl Fn(usize) -> bool) -> Vec<usize> {
    (0..comp.columns.len()).filter(|c| has(*c)).collect()
}

/// The columns with a clip in this row.
pub fn row_columns(comp: &Comp, deck: usize, row: usize) -> Vec<usize> {
    filled_columns(comp, |c| clip_at(comp, deck, row, c).is_some())
}

/// The columns of the current deck with a clip in any layer.
pub fn deck_columns(comp: &Comp) -> Vec<usize> {
    filled_columns(comp, |c| (0..comp.layers.len()).any(|l| clip_at(comp, comp.deck, l, c).is_some()))
}

fn wrap(c: isize, n: usize) -> usize {
    c.rem_euclid(n as isize) as usize
}

// ---------- groups (manual: Groups) ----------
pub fn group_of(comp: &Comp, li: usize) -> Option<&Group> {
    let id = comp.layers.get(li)?.group.as_deref()?;
    comp.groups.iter().find(|g| g.id == id)
}

pub fn group_members(comp: &Comp, gid: &str) -> Vec<usize> {
    (0..comp.layers.len()).filter(|i| comp.layers[*i].group.as_deref() == Some(gid)).collect()
}

/// Put the layers in a new order: order[new index] = old index.
pub fn permute_layers(comp: &mut Comp, rt: &mut Runtime, order: &[usize]) {
    fn pick<T: Clone>(v: &mut Vec<T>, order: &[usize]) {
        *v = order.iter().map(|o| v[*o].clone()).collect();
    }
    pick(&mut comp.layers, order);
    pick(&mut rt.layers, order);
    for d in &mut comp.decks {
        pick(&mut d.clips, order);
    }
    remap_layers(comp, rt, |i| order.iter().position(|o| *o == i));
}

/// Keep every group's layers next to each other (at the place of its lowest layer) and drop empty groups.
pub fn tidy_groups(comp: &mut Comp, rt: &mut Runtime) {
    let Comp { groups, layers, .. } = comp;
    groups.retain(|g| layers.iter().any(|l| l.group.as_ref() == Some(&g.id)));
    for l in layers.iter_mut() {
        if l.group.as_ref().is_some_and(|id| !groups.iter().any(|g| g.id == *id)) {
            l.group = None;
        }
    }
    let mut order = Vec::new();
    for (i, l) in comp.layers.iter().enumerate() {
        if order.contains(&i) {
            continue;
        }
        match &l.group {
            Some(g) => order.extend(group_members(comp, g)),
            None => order.push(i),
        }
    }
    if order.iter().enumerate().any(|(n, o)| n != *o) {
        permute_layers(comp, rt, &order);
    }
}

pub enum GroupChoice<'a> {
    New,
    Into(&'a str),
    None,
}

/// Put a layer into a group, a new group or none. Returns the group id.
pub fn set_layer_group(comp: &mut Comp, rt: &mut Runtime, li: usize, to: GroupChoice, d: &Defaults) -> Option<String> {
    let gid = match to {
        GroupChoice::New => {
            let g = Group::new(comp.groups.len() + 1);
            let id = g.id.clone();
            comp.groups.push(g);
            Some(id)
        }
        GroupChoice::Into(id) => Some(id.to_string()),
        GroupChoice::None => None,
    };
    let old = comp.layers[li].group.clone();
    if old == gid {
        return gid;
    }
    comp.layers[li].group.clone_from(&gid);
    // "A group can never be empty ... when you drag the last layer out of the group, Resolume will create a
    // new empty layer in its place."
    if old.is_some() && !comp.layers.iter().any(|l| l.group == old) {
        add_layer(comp, rt, d, li);
        comp.layers[li].group = old;
    }
    tidy_groups(comp, rt);
    gid
}

/// Take the group away; its layers stay.
pub fn ungroup(comp: &mut Comp, rt: &mut Runtime, gid: &str) {
    for l in comp.layers.iter_mut().filter(|l| l.group.as_deref() == Some(gid)) {
        l.group = None;
    }
    tidy_groups(comp, rt);
}

/// Group column trigger: start the clips of one column in the group's layers only.
pub fn trigger_group_column(comp: &Comp, rt: &mut Runtime, gid: &str, col: usize) {
    for l in group_members(comp, gid) {
        if let Some(clip) = clip_at(comp, comp.deck, l, col) {
            let ignore = clip.column_trigger == "Ignore" || (comp.layers[l].ignore_column_trigger && clip.column_trigger != "Trigger");
            if !ignore {
                trigger(comp, rt, l, col);
            }
        }
    }
}

pub fn clear_group(comp: &Comp, rt: &mut Runtime, gid: &str) {
    for l in group_members(comp, gid) {
        clear_layer(comp, rt, l);
    }
}

/// Lock Content, on the layer or on its group.
pub fn layer_locked(comp: &Comp, li: usize) -> bool {
    comp.layers.get(li).is_some_and(|l| l.locked) || group_of(comp, li).is_some_and(|g| g.locked)
}

// ---------- triggering ----------
/// Clip Target (manual: Clips > Trigger Settings): the layer a clip of `row` plays in.
fn target_layer(comp: &Comp, rt: &Runtime, row: usize, col: usize, deck: usize, clip: &Clip) -> usize {
    let target = if matches!(&*clip.target, "" | "Composition Determined") { &comp.clip_target } else { &clip.target };
    if target == "Own Layer" || target.is_empty() {
        return row;
    }
    if let Some(already) = playing_layer(rt, deck, row, col) {
        return already; // triggering it again restarts it where it plays
    }
    if target == "Active Layer" {
        return rt.active_layer.unwrap_or(row).min(comp.layers.len() - 1);
    }
    (0..rt.layers.len()).find(|i| rt.layers[*i].playing.is_none() && !layer_locked(comp, *i)).unwrap_or(row)
}

/// Seconds one pass of the clip takes. `media` is the length of its file, when known.
pub fn clip_duration(clip: &Clip, comp: &Comp, media: Option<f64>) -> f64 {
    let known = |v: f64| Some(v).filter(|v| *v != 0.0 && !v.is_nan());
    if clip.transport == "BPM Sync" {
        return (clip.beats * 60.0) / comp.tempo.bpm;
    }
    let own = known(clip.duration).unwrap_or(K::GEN_DURATION);
    match clip.source.str("type") {
        "video" | "audio" => media.and_then(known).unwrap_or(own),
        "sequence" => {
            let files = clip.source.0.get("files").and_then(Value::as_array).map_or(0, Vec::len).max(1);
            (files as f64 / clip.source.num("fps").and_then(known).unwrap_or(25.0)).max(0.04)
        }
        _ => own,
    }
}

/// How a trigger differs from a plain click on the slot.
#[derive(Clone, Copy, Default)]
pub(super) struct How {
    pub deck: Option<usize>,
    /// Don't wait for the beat.
    pub now: bool,
    pub to_layer: Option<usize>,
}

/// Start the clip of slot (row, col) of the current deck, after beat snap. Returns the layer it plays in.
pub fn trigger(comp: &Comp, rt: &mut Runtime, row: usize, col: usize) -> Option<usize> {
    trigger_how(comp, rt, row, col, How::default())
}

/// Start a clip without waiting for the beat.
pub fn trigger_now(comp: &Comp, rt: &mut Runtime, row: usize, col: usize) -> Option<usize> {
    trigger_how(comp, rt, row, col, How { now: true, ..How::default() })
}

pub(super) fn trigger_how(comp: &Comp, rt: &mut Runtime, row: usize, col: usize, how: How) -> Option<usize> {
    let deck = how.deck.unwrap_or(comp.deck);
    let clip = clip_at(comp, deck, row, col)?;
    let layer = how.to_layer.unwrap_or_else(|| target_layer(comp, rt, row, col, deck, clip));
    if layer_locked(comp, layer) {
        return None; // Lock Content: no other clip can be triggered into the layer
    }
    let snap_name = if matches!(&*clip.beat_snap, "" | "Composition Determined") { &comp.beat_snap } else { &clip.beat_snap };
    let snap = K::BEAT_SNAPS.iter().find(|b| b.0 == snap_name).map_or(0.0, |b| b.1);
    if snap > 0.0 && !how.now {
        let at = ((rt.beat + 1e-6) / snap).ceil() * snap;
        rt.pending.retain(|p| p.layer != row);
        rt.pending.push(Pending { layer: row, col, deck, at, clip_id: clip.id.clone() });
        return None;
    }
    let transition = &comp.layers[layer].transition;
    let was = rt.layers[layer].playing.take();
    rt.layers[layer].leaving = match &was {
        // a Random transition picks its blend now, so every output draws the same one
        Some(p) if transition.duration > 0.0 => {
            Some(Leaving { play: p.clone(), progress: 0.0, blend: (transition.blend == "Random").then(|| K::BLENDS[rt.rng.below(K::BLENDS.len())].to_string()) })
        }
        _ => None,
    };
    // "Play Mode Away": where a clip picks up when it is triggered again (0x1006ab448).
    let mut pos = start_of(clip);
    let mut t = 0.0;
    let same = was.as_ref().is_some_and(|p| p.clip_id == clip.id);
    if let Some(mem) = rt.memory.get(&clip.id).filter(|_| clip.play_mode_away != "Restart" && !same) {
        let relative = clip.play_mode_away == "Relative";
        let away = if relative { rt.clock - mem.at } else { 0.0 };
        let dir = if clip.direction == 0 { 1.0 } else { f64::from(clip.direction) };
        let at = mem.pos + (away * comp.speed * clip.speed * dir) / clip_duration(clip, comp, None);
        let span = (clip.out_point - clip.in_point).max(0.01);
        pos = clip.in_point + (((at - clip.in_point) % span) + span) % span;
        t = mem.t + away;
    }
    if let Some(p) = &was {
        remember(rt, p);
    }
    let dir = if clip.direction == 0 { 1 } else { clip.direction };
    rt.layers[layer].playing = Some(Playing { deck, col, row, clip_id: clip.id.clone(), pos, t, dir, loops: 0, gspeed: 1.0, loop_start: None, played: 0.0, held: false });
    Some(layer)
}

pub fn start_of(clip: &Clip) -> f64 {
    if clip.direction < 0 {
        clip.out_point
    } else {
        clip.in_point
    }
}

fn remember(rt: &mut Runtime, p: &Playing) {
    rt.memory.insert(p.clip_id.clone(), Memory { pos: p.pos, t: p.t, at: rt.clock });
}

/// Trigger style after "Layer Determined" / "Composition Determined".
pub fn effective_trigger_style<'a>(comp: &'a Comp, li: usize, clip: &'a Clip) -> &'a str {
    if !matches!(&*clip.trigger_style, "" | "Layer Determined") {
        return &clip.trigger_style;
    }
    match comp.layers.get(li).map(|l| &*l.trigger_style) {
        Some(s) if !matches!(s, "" | "Composition Determined") => s,
        _ if comp.trigger_style.is_empty() => "Normal",
        _ => &comp.trigger_style,
    }
}

pub fn trigger_column(comp: &Comp, rt: &mut Runtime, col: usize) {
    for (l, lay) in comp.layers.iter().enumerate() {
        let Some(clip) = clip_at(comp, comp.deck, l, col) else { continue };
        // Ignore Column Trigger: the layer keeps playing, unless the clip says Trigger (support/en/layers)
        let layer_ignores = lay.ignore_column_trigger || group_of(comp, l).is_some_and(|g| g.ignore_column_trigger);
        if clip.column_trigger != "Ignore" && (clip.column_trigger == "Trigger" || !layer_ignores) {
            trigger(comp, rt, l, col);
        }
    }
}

/// After layers, columns or decks moved: point queued triggers at their clips again, drop the lost ones.
pub fn remap_pending(comp: &Comp, rt: &mut Runtime) {
    rt.pending.retain_mut(|p| {
        let at = find_clip(comp, &p.clip_id);
        if let Some(at) = at {
            (p.deck, p.layer, p.col) = at;
        }
        at.is_some()
    });
}

/// Eject what the layer plays (not when its content is locked).
pub fn clear_layer(comp: &Comp, rt: &mut Runtime, l: usize) {
    if layer_locked(comp, l) {
        return;
    }
    if let Some(p) = rt.layers[l].playing.take() {
        remember(rt, &p);
    }
    rt.layers[l].leaving = None;
    rt.pending.retain(|p| p.layer != l);
}

pub fn current_column(comp: &Comp, rt: &Runtime) -> Option<usize> {
    rt.layers.iter().rev().filter_map(|l| l.playing.as_ref()).find(|p| p.deck == comp.deck).map(|p| p.col)
}

/// Trigger the next (dir 1) or previous (-1) column that has clips.
pub fn step_column(comp: &Comp, rt: &mut Runtime, dir: isize) {
    let n = comp.columns.len();
    let from = current_column(comp, rt).map_or(-1, |c| c as isize);
    let filled = deck_columns(comp);
    if let Some(c) = (1..=n as isize).map(|i| wrap(from + dir * i, n)).find(|c| filled.contains(c)) {
        trigger_column(comp, rt, c);
    }
}

/// Previous / next clip in a layer (layer transition controls).
pub fn step_layer_clip(comp: &Comp, rt: &mut Runtime, li: usize, dir: isize) {
    let n = comp.columns.len();
    let from = match rt.layers.get(li).and_then(|l| l.playing.as_ref()) {
        Some(p) if p.deck == comp.deck => p.col as isize,
        _ if dir > 0 => -1,
        _ => n as isize,
    };
    if let Some(c) = (1..=n as isize).map(|i| wrap(from + dir * i, n)).find(|c| clip_at(comp, comp.deck, li, *c).is_some()) {
        trigger(comp, rt, li, c);
    }
}

// ---------- tempo ----------
pub fn clamp_bpm(b: f64) -> f64 {
    b.max(K::TEMPO_MIN).min(K::TEMPO_MAX)
}

pub fn effective_bpm(comp: &Comp, rt: &Runtime, nudge_range: f64) -> f64 {
    clamp_bpm(comp.tempo.bpm * (1.0 + (rt.nudge * nudge_range) / 100.0))
}

/// Tap tempo; `now` in seconds.
pub fn tap(comp: &mut Comp, rt: &mut Runtime, now: f64) {
    if rt.taps.last().is_some_and(|t| now - t > K::TAP_RESET_GAP) {
        rt.taps.clear();
    }
    rt.taps.push(now);
    if rt.taps.len() > K::TAP_MAX_INTERVALS + 1 {
        rt.taps.remove(0);
    }
    let span = now - rt.taps[0];
    if span > 0.0 {
        comp.tempo.bpm = clamp_bpm((60.0 * (rt.taps.len() - 1) as f64) / span);
        rt.beat = rt.beat.floor();
    }
}

// ---------- crossfader (curves 0x100e2dd60 / 0x100e2dc90 / 0x100e2dd48) ----------
/// How much of side A and side B is seen with the crossfader at x (-1..1).
pub fn xf_gains(curve: &str, x: f64) -> [f64; 2] {
    let p = x * 0.5 + 0.5;
    let a = match curve {
        "Cut" => f64::from(u8::from(x < 0.0)),
        "Gentle" | "Fast" => {
            let k = if curve == "Gentle" { 1.0 } else { 2.0 };
            let lo = 0.5 - 0.5 / k;
            let hi = 1.0 - lo;
            if p < lo {
                1.0
            } else if p > hi {
                0.0
            } else {
                let turn = ((p - lo) / (hi - lo)) * std::f64::consts::PI + 0.5 * std::f64::consts::PI;
                (turn.sin() + 1.0) * 0.5
            }
        }
        _ => return [1.0 - p, p],
    };
    [a, 1.0 - a]
}

/// A crossfader side button (target -1 = A, 1 = B) is pressed.
pub fn xf_press(comp: &mut Comp, rt: &mut Runtime, target: f64) {
    let xf = &mut comp.crossfader;
    match &*xf.behaviour {
        "Cut & Return" => {
            rt.xf_return.get_or_insert(xf.phase);
            xf.phase = target;
        }
        // estimated: on that side already -> jump to the other side
        "Jump" => xf.phase = if xf.phase == target { -target } else { target },
        "Fade (Legacy)" => rt.xf_fade = Some(target),
        _ => xf.phase = target,
    }
}

pub fn xf_release(comp: &mut Comp, rt: &mut Runtime) {
    if let Some(back) = rt.xf_return.take() {
        comp.crossfader.phase = back;
    }
}

// ---------- time step ----------
pub fn sync_layers(comp: &Comp, rt: &mut Runtime) {
    rt.layers.resize_with(comp.layers.len(), LayerState::default);
}

/// Same as Arena's tempo driver (0x100f78c64): elapsed ms divided by the beat length 60000 / BPM.
fn beats_in(dt: f64, bpm: f64) -> f64 {
    (dt * 1000.0) / (K::MS_PER_MINUTE / bpm)
}

/// Move the show forward by dt seconds.
pub fn update(comp: &mut Comp, rt: &mut Runtime, dt: f64, nudge_range: f64, media: Media) {
    sync_layers(comp, rt);
    rt.clock += dt;
    let prev_beat = rt.beat;
    let bpm = effective_bpm(comp, rt, nudge_range);
    if !rt.paused {
        rt.beat += beats_in(dt, bpm);
    }
    // beat-snapped triggers
    let (due, later) = std::mem::take(&mut rt.pending).into_iter().partition(|p| p.at <= rt.beat);
    rt.pending = later;
    let due: Vec<Pending> = due;
    for p in due {
        if clip_at(comp, p.deck, p.layer, p.col).is_some_and(|c| c.id == p.clip_id) {
            trigger_how(comp, rt, p.layer, p.col, How { deck: Some(p.deck), now: true, to_layer: None });
        }
    }
    // crossfader fade: "a slow fade to the clicked bus over 4 beats" (manual, Composition > Crossfader)
    if let Some(to) = rt.xf_fade {
        let phase = &mut comp.crossfader.phase;
        let step = ((dt * bpm) / 60.0 * (K::XF_MAX - K::XF_MIN)) / K::XF_FADE_BEATS;
        if (to - *phase).abs() <= step {
            *phase = to;
            rt.xf_fade = None;
        } else {
            *phase += step * (to - *phase).signum();
        }
    }
    for li in 0..comp.layers.len() {
        play_layer(comp, rt, li, dt, prev_beat, media);
    }
    comp_autopilot(comp, rt, dt, prev_beat);
}

/// Move one layer's clip forward, and do what its end asks for.
fn play_layer(comp: &Comp, rt: &mut Runtime, li: usize, dt: f64, prev_beat: f64, media: Media) {
    let lay = &comp.layers[li];
    let state = &mut rt.layers[li];
    let level = lay.opacity * lay.master;
    // Fader Start (support/en/clips): bringing the layer up from zero restarts its clip.
    let raised = state.last_level == Some(0.0) && level > 0.0;
    state.last_level = Some(level);
    if let Some(leaving) = &mut state.leaving {
        leaving.play.t += dt * comp.speed;
        leaving.progress += if lay.transition.duration > 0.0 { dt / lay.transition.duration } else { 1.0 };
        if leaving.progress >= 1.0 {
            state.leaving = None;
        }
    }
    let Some(mut p) = state.playing.take() else { return };
    let Some(clip) = play_clip(comp, &p) else { return }; // its clip is gone
    if raised && (lay.fader_start || clip.fader_start) {
        p.pos = start_of(clip);
        p.t = 0.0;
    }
    let (lo, hi) = (clip.in_point, clip.out_point);
    let within = |v: f64| v.max(lo).min(hi);
    let dur = clip_duration(clip, comp, media(clip));
    p.gspeed = group_of(comp, li).map_or(1.0, |g| g.speed); // a group has its own master speed

    // SMPTE transport: the incoming timecode sets the position; without a signal the clip waits
    if clip.transport == "SMPTE" {
        if let Some(tc) = rt.timecode.filter(|tc| tc.running) {
            p.pos = ((tc.time - clip.smpte_offset.unwrap_or(0.0)) / dur).min(hi).max(lo);
            p.t = p.pos * dur;
        }
        rt.layers[li].playing = Some(p);
        return;
    }
    let span = (hi - lo).max(0.01);
    let (moved, seconds) = advance(clip, comp, &p, dt, dur);
    p.pos += moved;
    p.t += seconds;
    // BeatLoopr: keep repeating the last few beats from where it was switched on
    if clip.beat_loop.on {
        let len = span.min(((clip.beat_loop.beats * 60.0) / comp.tempo.bpm) / dur);
        let from = *p.loop_start.get_or_insert_with(|| (p.pos - if p.dir < 0 { len } else { 0.0 }).min(hi - len).max(lo));
        if p.pos > from + len {
            p.pos = from + ((p.pos - from) % len);
        } else if p.pos < from {
            p.pos = from + len - ((from - p.pos) % len);
        }
    } else {
        p.loop_start = None;
    }
    let mut ended = false;
    let mut cleared = false;
    let random = clip.play_mode == "Random";
    // Random never reaches an end of its own: one clip length of playing counts as a loop.
    if random {
        p.played += moved.abs();
        if p.played >= span {
            p.played -= span;
            ended = true;
            p.loops += 1;
        }
    }
    if p.pos > hi || p.pos < lo {
        match &*clip.play_mode {
            "Bounce" => {
                p.dir = -p.dir;
                p.pos = within(p.pos);
                ended = true;
            }
            "Random" => p.pos = lo + rt.rng.next() * span,
            "Play Once & Clear" => {
                ended = true;
                cleared = true;
            }
            "Play Once & Hold" => {
                p.pos = within(p.pos);
                ended = !p.held;
                p.held = true;
            }
            _ => {
                p.pos = if p.pos > hi { lo + ((p.pos - hi) % span) } else { hi - ((lo - p.pos) % span) };
                ended = true;
            }
        }
        if ended {
            p.loops += 1;
        }
    }
    // Random play mode also jumps on every beat
    if random && rt.beat.floor() != prev_beat.floor() {
        p.pos = lo + rt.rng.next() * span;
    }
    let (row, col, deck, loops) = (p.row, p.col, p.deck, p.loops);
    if !cleared {
        rt.layers[li].playing = Some(p);
    }
    if ended {
        let own_action = !matches!(&*clip.autopilot_action, "" | "Layer Determined");
        if (lay.autopilot != "Off" || own_action) && f64::from(loops) % clip.autopilot_loops.max(1.0) == 0.0 {
            autopilot(comp, rt, li, clip, (deck, row, col));
        }
        clip_ended(comp, rt, li, if deck < comp.decks.len() { deck } else { comp.deck });
    }
}

/// How far a playing clip moves in dt seconds: (part of the clip, seconds for generators). The master speed "has
/// no effect on BPM-synced clips, as those are controlled by the master BPM clock" (manual, Composition > Properties).
fn advance(clip: &Clip, comp: &Comp, p: &Playing, dt: f64, dur: f64) -> (f64, f64) {
    let synced = clip.transport == "BPM Sync";
    let speed = if synced { 1.0 } else { comp.speed * p.gspeed * clip.speed };
    let secs = dt * speed * if clip.direction == 0 { 0.0 } else { f64::from(p.dir) };
    // generators keep continuous seconds, so their motion never jumps at a loop
    (secs / dur, secs * if synced { K::GEN_DURATION / dur } else { 1.0 })
}

/// Where the sound of a clip is, in seconds of its file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sounding {
    pub at: f64,
    /// Seconds of the file a second; negative backwards.
    pub speed: f64,
    /// The part that is repeated without a gap.
    pub lap: Option<(f64, f64)>,
}

pub fn sounding(clip: &Clip, comp: &Comp, rt: &Runtime, li: usize, p: &Playing, media: Option<f64>) -> Sounding {
    let dur = clip_duration(clip, comp, media);
    // a sound that was added to a clip runs along with the clip's own file
    let file = media.filter(|_| clip.source.is(&["video", "audio"])).unwrap_or(dur);
    if clip.transport == "SMPTE" {
        let runs = rt.timecode.is_some_and(|t| t.running) && p.pos > clip.in_point && p.pos < clip.out_point;
        return Sounding { at: p.pos * file, speed: if runs { file / dur } else { 0.0 }, lap: None };
    }
    let speed = if p.held { 0.0 } else { advance(clip, comp, p, 1.0, dur).0 * file };
    let moves_on = comp.layers[li].autopilot != "Off" || !matches!(&*clip.autopilot_action, "" | "Layer Determined");
    let lap = if let (true, Some(from)) = (clip.beat_loop.on, p.loop_start) {
        Some((from, from + ((clip.beat_loop.beats * 60.0) / comp.tempo.bpm / dur).min(clip.out_point - clip.in_point)))
    } else {
        (!moves_on && !matches!(&*clip.play_mode, "Bounce" | "Random" | "Play Once & Clear" | "Play Once & Hold")).then_some((clip.in_point, clip.out_point))
    };
    Sounding { at: p.pos * file, speed, lap: lap.map(|(a, b)| (a * file, b * file)) }
}

/// Carry only the beat and the playheads forward, between two updates: nothing is triggered, ended or randomised.
/// The app has no use for it; the recorded shows in testdata/replay.json do.
#[cfg(test)]
pub fn extrapolate(comp: &Comp, rt: &mut Runtime, dt: f64, nudge_range: f64, media: Media) {
    sync_layers(comp, rt);
    rt.clock += dt;
    if !rt.paused {
        rt.beat += beats_in(dt, effective_bpm(comp, rt, nudge_range));
    }
    for state in &mut rt.layers {
        if let Some(l) = &mut state.leaving {
            l.play.t += dt * comp.speed;
        }
        let Some(p) = &mut state.playing else { continue };
        let Some(clip) = play_clip(comp, p).filter(|c| c.transport != "SMPTE") else { continue };
        let (moved, seconds) = advance(clip, comp, p, dt, clip_duration(clip, comp, media(clip)));
        p.t += seconds;
        p.pos = (p.pos + moved).max(clip.in_point).min(clip.out_point);
    }
}

// ---------- Auto Pilot ----------
/// Composition Auto Pilot by clip: the chosen clip (top, bottom, shortest, longest) finishing moves to the next column.
fn clip_ended(comp: &Comp, rt: &mut Runtime, li: usize, deck: usize) {
    let ap = &comp.autopilot;
    if ap.target == "Off" || deck != comp.deck {
        return;
    }
    let playing = rt.layers.iter().enumerate().filter_map(|(i, l)| Some((i, clip_duration(play_clip(comp, l.playing.as_ref()?)?, comp, None))));
    let playing: Vec<(usize, f64)> = playing.collect();
    let mut by_length = playing.clone();
    by_length.sort_by(|a, b| a.1.total_cmp(&b.1));
    let pick = match &*ap.duration {
        "Top Clip" => playing.last(),
        "Bottom Clip" => playing.first(),
        "Shortest Clip" => by_length.first(),
        "Longest Clip" => by_length.last(),
        _ => None,
    };
    if pick.is_some_and(|p| p.0 == li) {
        step_comp(comp, rt);
    }
}

fn comp_autopilot(comp: &Comp, rt: &mut Runtime, dt: f64, prev_beat: f64) {
    let ap = &comp.autopilot;
    let passed = match &*ap.duration {
        "Seconds" => dt,
        "Beats" => rt.beat - prev_beat,
        _ => return,
    };
    if ap.target == "Off" {
        return;
    }
    rt.ap_timer += passed;
    if rt.ap_timer >= ap.amount.max(0.25) {
        rt.ap_timer = 0.0;
        step_comp(comp, rt);
    }
}

/// Random pick (support/en/autopilot): Other never repeats the current one, Any may, Bag plays each once per shuffle.
fn pick_random(rt: &mut Runtime, items: &[usize], current: Option<usize>, mode: &str, key: &str) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    if mode == "Any" {
        return Some(items[rt.rng.below(items.len())]);
    }
    let mut others: Vec<usize> = items.iter().copied().filter(|x| Some(*x) != current).collect();
    if others.is_empty() {
        others = items.to_vec();
    }
    if mode != "Bag" {
        return Some(others[rt.rng.below(others.len())]);
    }
    let mut bag = rt.bags.remove(key).unwrap_or_default();
    bag.retain(|x| items.contains(x));
    if bag.is_empty() {
        bag = others;
    }
    let v = bag.remove(rt.rng.below(bag.len()));
    if !bag.is_empty() {
        rt.bags.insert(key.into(), bag);
    }
    Some(v)
}

fn step_comp(comp: &Comp, rt: &mut Runtime) {
    let ap = &comp.autopilot;
    let cols = deck_columns(comp);
    let (Some(first), Some(last)) = (cols.first(), cols.last()) else { return };
    let cur = current_column(comp, rt);
    if ap.target == "Play Random Column" {
        if let Some(c) = pick_random(rt, &cols, cur, &ap.random, "comp") {
            trigger_column(comp, rt, c);
        }
        return;
    }
    let back = ap.target == "Play Previous Column";
    // Looping (on by default): after the last column with clips, start over; off: repeat the last one.
    match cur {
        Some(c) if !ap.looping && (if back { c <= *first } else { c >= *last }) => trigger_column(comp, rt, c),
        _ => step_column(comp, rt, if back { -1 } else { 1 }),
    }
}

/// Auto Pilot for the clip of slot (deck, row, col) that just finished in layer li: play another clip of that row there.
fn autopilot(comp: &Comp, rt: &mut Runtime, li: usize, clip: &Clip, (deck, row, col): (usize, usize, usize)) {
    let lay = &comp.layers[li];
    let n = comp.columns.len();
    let how = How { deck: Some(deck), now: true, to_layer: Some(li) };
    // Clip actions (support/en/autopilot): a clip may override what the layer wants.
    let mode = if matches!(&*clip.autopilot_action, "" | "Layer Determined") { &lay.autopilot } else { &clip.autopilot_action };
    let cols = row_columns(comp, deck, row);
    let to = match &**mode {
        "Do Nothing" => None,
        "Play Specific Clip" => cols.iter().copied().find(|c| clip_at(comp, deck, row, *c).map(|c| &c.id) == clip.autopilot_clip_id.as_ref()),
        "Play First Clip" => cols.first().copied(),
        "Play Last Clip" => cols.last().copied(),
        "Play Random Clip" => pick_random(rt, &cols, Some(col), &lay.autopilot_random, &format!("layer{li}")),
        _ => {
            let d = if mode == "Play Previous Clip" { -1 } else { 1 };
            let mut next = (1..=n as isize).map(|i| wrap(col as isize + d * i, n));
            if lay.skip_empty {
                next.find(|c| cols.contains(c))
            } else {
                // Skip Empty off: an empty slot stops the layer (meaning estimated from the name)
                let c = next.next().filter(|c| cols.contains(c));
                if c.is_none() {
                    clear_layer(comp, rt, li);
                }
                c
            }
        }
    };
    if let Some(c) = to {
        trigger_how(comp, rt, row, c, how);
    }
}

// ---------- what is seen ----------
/// Is the layer switched on (bypass and solo, of the layer and of its group)?
pub fn layer_on(comp: &Comp, li: usize) -> bool {
    let lay = &comp.layers[li];
    let g = group_of(comp, li);
    if lay.bypass || g.is_some_and(|g| g.bypass) {
        return false;
    }
    // solo inside a group only concerns that group: what happens in the group, stays in the group
    if !lay.solo && g.is_some_and(|g| comp.layers.iter().any(|l| l.solo && l.group.as_ref() == Some(&g.id))) {
        return false;
    }
    let solo_outside = comp.layers.iter().any(|l| l.group.is_none() && l.solo) || comp.groups.iter().any(|g| g.solo);
    !solo_outside || g.map_or(lay.solo, |g| g.solo)
}

pub fn layer_visible(comp: &Comp, rt: &Runtime, li: usize) -> bool {
    layer_on(comp, li) && rt.layers.get(li).is_some_and(|l| l.playing.is_some() || l.leaving.is_some())
}

// ---------- structure edits ----------
/// Layers moved: `map(old index)` gives the new index, or None when the layer is gone.
fn remap_layers(comp: &mut Comp, rt: &mut Runtime, map: impl Fn(usize) -> Option<usize>) {
    remap(comp, rt, |p| map(p.row).map(|n| p.row = n).is_some(), |p| map(p.layer).map(|n| p.layer = n).is_some());
    rt.active_layer = rt.active_layer.map(|a| map(a).unwrap_or(0));
}

fn remap_columns(comp: &mut Comp, rt: &mut Runtime, map: impl Fn(usize) -> Option<usize>) {
    remap(comp, rt, |p| map(p.col).map(|n| p.col = n).is_some(), |p| map(p.col).map(|n| p.col = n).is_some());
}

/// Point everything at its new place; the functions say false when that place is gone.
fn remap(comp: &mut Comp, rt: &mut Runtime, playing: impl Fn(&mut Playing) -> bool, persistent: impl Fn(&mut Persistent) -> bool) {
    for l in &mut rt.layers {
        l.playing = l.playing.take().and_then(|mut p| playing(&mut p).then_some(p));
        l.leaving = l.leaving.take().and_then(|mut x| playing(&mut x.play).then_some(x));
    }
    comp.persistent.retain_mut(persistent);
    remap_pending(comp, rt);
}

fn after_insert(at: usize) -> impl Fn(usize) -> Option<usize> {
    move |i| Some(if i >= at { i + 1 } else { i })
}
fn after_remove(at: usize) -> impl Fn(usize) -> Option<usize> {
    move |i| if i == at { None } else { Some(if i > at { i - 1 } else { i }) }
}

/// New layer at stack position `at` (comp.layers.len() = on top).
pub fn add_layer(comp: &mut Comp, rt: &mut Runtime, d: &Defaults, at: usize) {
    comp.layers.insert(at, Layer::new(comp.layers.len(), d));
    for deck in &mut comp.decks {
        deck.clips.insert(at, vec![None; comp.columns.len()]);
    }
    rt.layers.insert(at, LayerState::default());
    remap_layers(comp, rt, after_insert(at));
}

/// Remove a layer; the last one stays.
pub fn remove_layer(comp: &mut Comp, rt: &mut Runtime, li: usize) {
    if comp.layers.len() <= 1 {
        return;
    }
    comp.layers.remove(li);
    for deck in &mut comp.decks {
        deck.clips.remove(li);
    }
    rt.layers.remove(li);
    remap_layers(comp, rt, after_remove(li));
    tidy_groups(comp, rt);
}

/// A copy of a layer right above it, with its settings and its clips in every deck. Returns its place.
pub fn duplicate_layer(comp: &mut Comp, rt: &mut Runtime, li: usize, d: &Defaults) -> usize {
    let at = li + 1;
    add_layer(comp, rt, d, at);
    let mut copy = comp.layers[li].clone();
    copy.id = uid();
    if !copy.name.contains('#') {
        copy.name += " copy";
    }
    for e in &mut copy.effects {
        e.id = uid();
    }
    comp.layers[at] = copy;
    for deck in &mut comp.decks {
        deck.clips[at] = deck.clips[li].clone();
        for c in deck.clips[at].iter_mut().flatten() {
            c.id = uid();
        }
    }
    at
}

/// Clear Clips: empty the layer's slots in the current deck, keep the layer.
pub fn clear_layer_clips(comp: &mut Comp, rt: &mut Runtime, li: usize) {
    clear_layer(comp, rt, li);
    comp.decks[comp.deck].clips[li] = vec![None; comp.columns.len()];
    comp.persistent.retain(|p| p.layer != li);
}

/// "Trigger first clip on load": after a show has loaded, start the first clip of the layers that ask for it.
pub fn trigger_first_clips(comp: &Comp, rt: &mut Runtime) {
    for li in 0..comp.layers.len() {
        if comp.layers[li].trigger_first {
            if let Some(c) = row_columns(comp, comp.deck, li).first() {
                trigger_how(comp, rt, li, *c, How { deck: None, now: true, to_layer: Some(li) });
            }
        }
    }
}

/// Move a layer to another place in the stack (manual: Layer Order).
pub fn move_layer(comp: &mut Comp, rt: &mut Runtime, from: usize, to: usize) {
    let n = comp.layers.len();
    if from == to || from >= n || to >= n {
        return;
    }
    let mut order: Vec<usize> = (0..n).collect();
    let moved = order.remove(from);
    order.insert(to, moved);
    permute_layers(comp, rt, &order);
}

/// Drag a layer onto another: it takes that place and joins (or leaves) the group of the layer it lands on.
pub fn drop_layer(comp: &mut Comp, rt: &mut Runtime, from: usize, to: usize, d: &Defaults) {
    let target = comp.layers.get(to).and_then(|l| l.group.clone());
    let id = comp.layers[from].id.clone();
    move_layer(comp, rt, from, to);
    if let Some(at) = comp.layers.iter().position(|l| l.id == id) {
        set_layer_group(comp, rt, at, target.as_deref().map_or(GroupChoice::None, GroupChoice::Into), d);
    }
}

/// New column at position `at` (comp.columns.len() = at the end).
pub fn add_column(comp: &mut Comp, rt: &mut Runtime, at: usize) {
    insert_column(comp, at);
    remap_columns(comp, rt, after_insert(at));
}

fn insert_column(comp: &mut Comp, at: usize) {
    comp.columns.insert(at, Column::new(format!("Column {}", comp.columns.len() + 1)));
    for row in comp.decks.iter_mut().flat_map(|d| &mut d.clips) {
        row.insert(at, None);
    }
}

/// Remove a column; the last one stays.
pub fn remove_column(comp: &mut Comp, rt: &mut Runtime, c: usize) {
    if comp.columns.len() <= 1 {
        return;
    }
    comp.columns.remove(c);
    for row in comp.decks.iter_mut().flat_map(|d| &mut d.clips) {
        row.remove(c);
    }
    remap_columns(comp, rt, after_remove(c));
}

pub fn add_deck(comp: &mut Comp) {
    comp.decks.push(Deck::empty(format!("Deck {}", comp.decks.len() + 1), comp.layers.len(), comp.columns.len()));
    comp.deck = comp.decks.len() - 1;
}

/// A copy of a deck, right after it.
pub fn duplicate_deck(comp: &mut Comp, i: usize) {
    let mut copy = comp.decks[i].clone();
    copy.id = uid();
    copy.name += " copy";
    copy.clips.iter_mut().flatten().flatten().for_each(|c| c.id = uid());
    comp.decks.insert(i + 1, copy);
    if comp.deck > i {
        comp.deck += 1;
    }
}

pub fn remove_deck(comp: &mut Comp, rt: &mut Runtime, i: usize) {
    if comp.decks.len() <= 1 {
        return;
    }
    comp.decks.remove(i);
    if comp.deck > i || comp.deck == comp.decks.len() {
        comp.deck -= 1;
    }
    for l in &mut rt.layers {
        l.leaving = None;
        match &mut l.playing {
            Some(p) if p.deck == i => l.playing = None,
            Some(p) if p.deck > i => p.deck -= 1,
            _ => {}
        }
    }
    remap_pending(comp, rt);
}

// ---------- clips in slots ----------
/// The next free slot of a layer in this deck; a new column when there is none.
pub fn first_empty(comp: &mut Comp, rt: &mut Runtime, layer: usize, from: usize) -> usize {
    (from..comp.columns.len()).find(|c| clip_at(comp, comp.deck, layer, *c).is_none()).unwrap_or_else(|| {
        add_column(comp, rt, comp.columns.len());
        comp.columns.len() - 1
    })
}

/// A copy of a clip, for another slot.
pub fn copy_clip(clip: &Clip) -> Clip {
    Clip { id: uid(), persistent: false, ..clip.clone() }
}

/// Take a clip to a slot of the current deck, swapping with what is there, or put a copy there.
pub fn move_clip(comp: &mut Comp, (deck, row, col): (usize, usize, usize), (to_row, to_col): (usize, usize), copy: bool) {
    let here = comp.deck;
    if (deck, row, col) == (here, to_row, to_col) {
        return;
    }
    let Some(from) = clip_at(comp, deck, row, col).cloned() else { return };
    if copy {
        return set_slot(comp, here, to_row, to_col, Some(copy_clip(&from)));
    }
    let there = clip_at(comp, here, to_row, to_col).cloned();
    set_slot(comp, deck, row, col, None);
    set_slot(comp, here, to_row, to_col, Some(Clip { persistent: false, ..from }));
    if there.is_some() && deck == here {
        set_slot(comp, deck, row, col, there.map(|c| Clip { persistent: false, ..c }));
    }
}

// ---------- persistent clips ----------
/// Make the clip of a slot persistent (shown in that slot in every deck) or put it back into the current deck.
pub fn set_persistent(comp: &mut Comp, layer: usize, col: usize, on: bool) {
    let deck = comp.deck;
    match persistent_at(comp, layer, col) {
        None if on => {
            if let Some(mut clip) = comp.decks[deck].clips[layer][col].take() {
                clip.persistent = true;
                comp.persistent.push(Persistent { layer, col, clip });
            }
        }
        Some(i) if !on => {
            let mut clip = comp.persistent.remove(i).clip;
            clip.persistent = false;
            // the slot may hold a covered clip: the freed clip takes the slot, the covered one moves to the next free slot
            if let Some(covered) = comp.decks[deck].clips[layer][col].replace(clip) {
                let free = (0..comp.columns.len()).find(|c| comp.decks[deck].clips[layer][*c].is_none() && persistent_at(comp, layer, *c).is_none());
                let c = free.unwrap_or_else(|| {
                    insert_column(comp, comp.columns.len());
                    comp.columns.len() - 1
                });
                comp.decks[deck].clips[layer][c] = Some(covered);
            }
        }
        _ => {}
    }
}

/// Put a clip (or nothing) into a slot, replacing a persistent clip there if there is one.
pub fn set_slot(comp: &mut Comp, deck: usize, layer: usize, col: usize, clip: Option<Clip>) {
    match (persistent_at(comp, layer, col), clip) {
        (Some(i), Some(clip)) => comp.persistent[i].clip = Clip { persistent: true, ..clip },
        (Some(i), None) => {
            comp.persistent.remove(i);
        }
        (None, clip) => comp.decks[deck].clips[layer][col] = clip,
    }
}

// ---------- opening files ----------
/// Fields saved as null (or as a number that couldn't be written) count as missing.
fn drop_nulls(v: &mut Value) {
    match v {
        Value::Object(m) => {
            m.retain(|_, x| !x.is_null());
            m.values_mut().for_each(drop_nulls);
        }
        Value::Array(a) => a.iter_mut().for_each(drop_nulls),
        _ => {}
    }
}

/// Add the fields of `base` that `v` doesn't have.
fn fill(v: &mut Value, base: &impl Serialize) {
    if let (Value::Object(v), Ok(Value::Object(base))) = (v, serde_json::to_value(base)) {
        for (k, x) in base {
            v.entry(k).or_insert(x);
        }
    }
}

fn items<'a>(v: &'a mut Value, key: &str) -> impl Iterator<Item = &'a mut Value> {
    v.get_mut(key).and_then(Value::as_array_mut).into_iter().flatten()
}

fn fix_effects(owner: &mut Value) {
    for e in items(owner, "effects") {
        let kind = e.get("kind").and_then(Value::as_str).unwrap_or("").to_string();
        for (i, v) in items(e, "values").enumerate().filter(|(_, v)| v.is_null()) {
            *v = K::effect(&kind).and_then(|ps| ps.get(i)).map_or(0.0, |p| p.1).into();
        }
        anim::migrate_effect(e);
    }
}

fn fix_clip(c: &mut Value) {
    let source = c.get("source").and_then(Value::as_object).cloned();
    let base = Clip::new(source.map_or_else(|| super::types::Source::generator("Plasma", 0.0), super::types::Source), None);
    fill(c, &base);
    fix_effects(c);
}

/// A saved show, with the gaps of older files filled and older settings brought up to date.
pub fn open(mut v: Value, d: &Defaults) -> Result<Comp, String> {
    if !v.is_object() {
        return Err("This file isn't an Arena Mixer composition.".into());
    }
    drop_nulls(&mut v);
    fill(&mut v, &Comp::example(d));
    fix_effects(&mut v);
    for (i, l) in items(&mut v, "layers").enumerate() {
        fill(l, &Layer::new(i, d));
        fix_effects(l);
    }
    for (i, g) in items(&mut v, "groups").enumerate() {
        fill(g, &Group::new(i + 1));
        fix_effects(g);
    }
    if let Some(p) = v.get_mut("persistent").and_then(Value::as_array_mut) {
        p.retain(|p| p.get("clip").is_some());
        p.iter_mut().filter_map(|p| p.get_mut("clip")).for_each(fix_clip);
    }
    // every deck has one row per layer and one slot per column
    let count = |key| v.get(key).and_then(Value::as_array).map_or(0, Vec::len);
    let (layers, columns) = (count("layers"), count("columns"));
    for deck in items(&mut v, "decks") {
        if let Some(rows) = deck.get_mut("clips").and_then(Value::as_array_mut) {
            rows.resize(layers, Value::Null);
            for row in rows {
                let mut slots = row.as_array_mut().map(std::mem::take).unwrap_or_default();
                slots.resize(columns, Value::Null);
                slots.iter_mut().filter(|c| c.is_object()).for_each(fix_clip);
                *row = slots.into();
            }
        }
    }
    let mut comp: Comp = serde_json::from_value(v).map_err(|e| format!("This composition can't be read: {e}"))?;

    if comp.dashboard.len() != K::DASHBOARD_SIZE {
        comp.dashboard = new_dashboard();
    }
    for l in &mut comp.layers {
        if let "Next" | "Previous" | "Random" = &*l.autopilot {
            l.autopilot = format!("Play {} Clip", l.autopilot);
        }
    }
    if !K::BEAT_SNAPS.iter().any(|b| b.0 == comp.beat_snap) {
        comp.beat_snap = "None".into();
    }
    if comp.decks.is_empty() {
        comp.decks.push(Deck::empty("Deck 1".into(), layers, columns));
    }
    comp.deck = comp.deck.min(comp.decks.len() - 1);
    comp.persistent.retain(|p| p.layer < layers && p.col < columns);
    let in_decks = comp.decks.iter_mut().flat_map(|d| &mut d.clips).flatten().flatten();
    for clip in in_decks.chain(comp.persistent.iter_mut().map(|p| &mut p.clip)) {
        text::migrate(clip);
    }
    let mut rt = Runtime::new(&comp);
    tidy_groups(&mut comp, &mut rt);
    Ok(comp)
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
