//! Plays the shows in testdata/replay.json, which were recorded with the rules of 0.4.1 (JavaScript; `git show
//! v0.4.1:app/tests/replay.mjs`), and compares after every action.
use super::anim::{animated, apply, restore, Levels};
use super::model::{self as M, clip_at, slot_at, GroupChoice, Playing};
use super::shortcuts::{apc_mini_mk2, default_keys, parse_midi, Kind, Selection, Session};
use super::types::{Clip, Comp, Defaults, Source};
use super::{constants as K, text, Rng};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

/// Ids of the recording and the ones made here for the same things.
type Ids = HashMap<String, String>;

const ID_KEYS: &[&str] = &["id", "group", "autopilotClipId", "dashId", "ref"];

/// The first difference between the recording and what came out here. `saved`: in saved files a missing value and an
/// empty one mean the same.
fn difference(js: &Value, rs: &Value, saved: bool, ids: &mut Ids, path: &str) -> Option<String> {
    let differs = || Some(format!("{path}: JavaScript {js}, Rust {rs}"));
    let empty = |v: &Value| match v {
        Value::Null | Value::Bool(false) => true,
        Value::Number(n) => n.as_f64() == Some(0.0),
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        Value::Bool(true) => false,
    };
    match (js, rs) {
        (Value::Number(a), Value::Number(b)) => {
            let (a, b) = (a.as_f64()?, b.as_f64()?);
            if (a - b).abs() <= 1e-9 * a.abs().max(1.0) { None } else { differs() }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => a.iter().zip(b).enumerate().find_map(|(i, (a, b))| difference(a, b, saved, ids, &format!("{path}[{i}]"))),
        (Value::Object(a), Value::Object(b)) => {
            let keys = a.keys().chain(b.keys().filter(|k| !a.contains_key(*k)));
            keys.into_iter().find_map(|k| difference(a.get(k).unwrap_or(&Value::Null), b.get(k).unwrap_or(&Value::Null), saved, ids, &format!("{path}.{k}")))
        }
        (Value::String(a), Value::String(b)) if a != b && ID_KEYS.iter().any(|k| path.ends_with(&format!(".{k}"))) => {
            if ids.entry(a.clone()).or_insert_with(|| b.clone()) == b { None } else { differs() }
        }
        _ if js == rs || (saved && empty(js) && empty(rs)) => None,
        _ => differs(),
    }
}

fn same(js: &Value, rs: &impl Serialize, ids: &mut Ids, what: &str) {
    if let Some(d) = difference(js, &serde_json::to_value(rs).unwrap(), true, ids, what) {
        panic!("{d}");
    }
}

/// An action with the ids of the recording replaced by ours.
fn translate(v: &Value, ids: &Ids) -> Value {
    match v {
        Value::String(s) => ids.get(s).unwrap_or(s).clone().into(),
        Value::Array(a) => a.iter().map(|v| translate(v, ids)).collect(),
        Value::Object(o) => o.iter().map(|(k, v)| (k.clone(), translate(v, ids))).collect::<serde_json::Map<_, _>>().into(),
        v => v.clone(),
    }
}

fn patch<T: Serialize + DeserializeOwned>(to: &mut T, with: &Value) {
    let mut v = serde_json::to_value(&*to).unwrap();
    v.as_object_mut().unwrap().extend(with.as_object().unwrap().clone());
    *to = serde_json::from_value(v).unwrap();
}

fn media(c: &Clip) -> Option<f64> {
    c.source.is(&["video"]).then_some(7.5)
}

fn act(s: &mut Session, op: &Value) {
    let d = &Defaults::default();
    let n = |i: usize| op[i].as_u64().unwrap() as usize;
    let f = |i: usize| op[i].as_f64().unwrap();
    let yes = |i: usize| op[i].as_bool().unwrap();
    let now = s.rt.clock;
    let Session { comp, rt, .. } = s;
    let deck = comp.deck;
    match op[0].as_str().unwrap() {
        "update" => M::update(comp, rt, f(1), K::NUDGE_RANGE_DEFAULT, &media),
        "extrapolate" => M::extrapolate(comp, rt, f(1), K::NUDGE_RANGE_DEFAULT, &|_| None),
        "trigger" => _ = M::trigger(comp, rt, n(1), n(2)),
        "column" => M::trigger_column(comp, rt, n(1)),
        "clear" => M::clear_layer(comp, rt, n(1)),
        "clearClips" => M::clear_layer_clips(comp, rt, n(1)),
        "first" => M::trigger_first_clips(comp, rt),
        "addLayer" => M::add_layer(comp, rt, d, n(1)),
        "removeLayer" => M::remove_layer(comp, rt, n(1)),
        "duplicateLayer" => _ = M::duplicate_layer(comp, rt, n(1), d),
        "moveLayer" => M::move_layer(comp, rt, n(1), n(2)),
        "dropLayer" => M::drop_layer(comp, rt, n(1), n(2), d),
        "addColumn" => M::add_column(comp, rt, n(1)),
        "removeColumn" => M::remove_column(comp, rt, n(1)),
        "addDeck" => M::add_deck(comp),
        "deck" => comp.deck = n(1),
        "group" => {
            let id = op[2].as_u64().map(|g| comp.groups[g as usize].id.clone());
            let to = match &id {
                Some(id) => GroupChoice::Into(id),
                None if op[2].is_null() => GroupChoice::None,
                None => GroupChoice::New,
            };
            M::set_layer_group(comp, rt, n(1), to, d);
        }
        "ungroup" => {
            let id = comp.groups[n(1)].id.clone();
            M::ungroup(comp, rt, &id);
        }
        "persistent" => M::set_persistent(comp, n(1), n(2), yes(3)),
        "setSlot" => M::set_slot(comp, deck, n(1), n(2), serde_json::from_value(op[3].clone()).unwrap()),
        "active" => rt.active_layer = Some(n(1)),
        "timecode" => rt.timecode = Some(M::Timecode { running: yes(1), time: f(2) }),
        "setComp" => patch(comp, &op[1]),
        "setLayer" => patch(&mut comp.layers[n(1)], &op[2]),
        "setGroup" => patch(&mut comp.groups[n(1)], &op[2]),
        "setClip" => patch(slot_at(comp, deck, n(1), n(2)).unwrap().get_mut(comp).unwrap(), &op[3]),
        "preset" => text::apply_preset(slot_at(comp, deck, n(1), n(2)).unwrap().get_mut(comp).unwrap(), op[3].as_str().unwrap()),
        "reopen" => *comp = M::open(serde_json::to_value(&*comp).unwrap(), d).unwrap(),
        "select" => {
            let at = |k: &str| op[1][k].as_u64().unwrap() as usize;
            s.sel = match op[1]["type"].as_str().unwrap() {
                "layer" => Selection::Layer(at("layer")),
                "clip" => Selection::Clip(at("layer"), at("col")),
                _ => Selection::Comp,
            };
        }
        "bind" => s.settings.shortcuts.midi = serde_json::from_value(op[1].clone()).unwrap(),
        "midi" => {
            let (src, ev) = parse_midi(&[n(1) as u8, n(2) as u8, n(3) as u8]).unwrap();
            s.dispatch(Kind::Midi, &src, ev, now);
        }
        "mouse" => s.mouse_moved(f(1), f(2)),
        other => panic!("unknown action {other}"),
    }
}

fn play(p: &Playing) -> Vec<Value> {
    vec![p.deck.into(), p.col.into(), p.row.into(), p.pos.into(), p.t.into(), p.dir.into(), p.loops.into(), p.played.into(), p.loop_start.into()]
}

fn state(Session { comp, rt, .. }: &Session) -> Value {
    let layers = rt.layers.iter().enumerate().map(|(i, l)| {
        let leaving = l.leaving.as_ref().map(|l| [play(&l.play), vec![l.progress.into(), l.blend.clone().into()]].concat());
        json!([l.playing.as_ref().map(play), leaving, l.last_level, M::layer_visible(comp, rt, i)])
    });
    json!({
        "beat": rt.beat, "paused": rt.paused, "nudge": rt.nudge, "clock": rt.clock, "xfFade": rt.xf_fade, "xfReturn": rt.xf_return, "apTimer": rt.ap_timer, "activeLayer": rt.active_layer,
        "phase": comp.crossfader.phase, "bpm": comp.tempo.bpm, "deck": comp.deck, "master": comp.master, "speed": comp.speed,
        "pending": rt.pending.iter().map(|p| json!([p.layer, p.col, p.deck, p.at])).collect::<Vec<_>>(), "bags": rt.bags, "layers": layers.collect::<Vec<_>>(),
    })
}

/// Every id of the show, in the order of the recording.
fn places(comp: &Comp) -> Vec<Option<&str>> {
    let layers = comp.layers.iter().map(|l| Some(&*l.id)).chain(comp.groups.iter().map(|g| Some(&*g.id)));
    let clips = comp.decks.iter().flat_map(|d| d.clips.iter().flatten()).map(|c| c.as_ref().map(|c| &*c.id));
    layers.chain(clips).chain(comp.persistent.iter().map(|p| Some(&*p.clip.id))).collect()
}

fn recording() -> Value {
    let kept = concat!(env!("CARGO_MANIFEST_DIR"), "/src/rules/testdata/replay.json");
    let path = std::env::var("REPLAY").unwrap_or_else(|_| kept.into());
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn list(v: &Value) -> &Vec<Value> {
    v.as_array().unwrap()
}

#[test]
fn recorded_shows_play_the_same() {
    let rec = recording();
    for run in list(&rec["runs"]) {
        let mut s = Session::new(M::open(rec["base"].clone(), &Defaults::default()).unwrap());
        s.rt.rng = Rng(run["seed"].as_u64().unwrap() as u32);
        let mut ids = Ids::new();
        for (i, step) in list(&run["steps"]).iter().enumerate() {
            let at = format!("show {} action {i} {}", run["seed"], step["op"]);
            act(&mut s, &translate(&step["op"], &ids));
            for new in step["ids"].as_array().into_iter().flatten() {
                let here = places(&s.comp)[new[0].as_u64().unwrap() as usize].unwrap_or_else(|| panic!("{at}: nothing at {new}"));
                ids.insert(new[1].as_str().unwrap().into(), here.into());
            }
            if let Some(d) = difference(&step["state"], &state(&s), false, &mut ids, "") {
                panic!("{at}\n{d}");
            }
            if let Some(want) = step.get("animated") {
                apply(&mut s.comp, &mut s.rt, Levels::default(), 0.016, None);
                let sorted = |v: &Value| {
                    let mut v = list(v).clone();
                    v.sort_by(|a, b| a[0].as_str().cmp(&b[0].as_str()).then(a[1].as_f64().unwrap().total_cmp(&b[1].as_f64().unwrap())));
                    Value::from(v)
                };
                let got = json!(animated(&mut s.comp, &s.rt));
                restore(&mut s.comp, &mut s.rt);
                same(&sorted(want), &sorted(&got), &mut ids, &format!("{at} animated"));
            }
            if let Some(want) = step.get("comp") {
                same(want, &s.comp, &mut ids, &format!("{at} show"));
            }
        }
    }
}

#[test]
fn tables_presets_and_old_texts_are_the_same() {
    let rec = recording();
    let mut ids = Ids::new();
    for (name, params) in rec["effects"].as_object().unwrap() {
        same(params, &K::effect(name).unwrap_or_else(|| panic!("no effect {name}")), &mut ids, name);
    }
    for (name, params) in rec["audioEffects"].as_object().unwrap() {
        same(params, &K::audio_effect(name).unwrap_or_else(|| panic!("no effect {name}")), &mut ids, name);
    }
    same(&rec["apc"], &apc_mini_mk2(), &mut ids, "APC preset");
    same(&rec["keys"], &default_keys(), &mut ids, "default keys");
    for old in list(&rec["old"]) {
        let file = json!({ "decks": [{ "clips": [[{ "id": "a", "source": old["source"] }]] }] });
        let comp = M::open(file, &Defaults::default()).unwrap();
        same(&old["out"], clip_at(&comp, 0, 0, 0).unwrap(), &mut ids, "old text");
    }
    for p in list(&rec["presets"]) {
        let name = p["name"].as_str().unwrap();
        let mut clip = Clip::new(text::new_source("animator"), None);
        text::apply_preset(&mut clip, name);
        same(&p["source"], &clip.source, &mut ids, name);
        same(&p["anims"], &clip.anims, &mut ids, name);
    }
    let _: Source = text::new_source("block");
}
