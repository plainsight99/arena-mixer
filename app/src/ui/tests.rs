//! The window worked with a mouse and keys that exist only here: what is clicked is found by its name.
use std::collections::BTreeMap;
use super::*;
use crate::rules::constants as K;
use egui::{pos2, Event, Key, Modifiers, PointerButton, Pos2};

struct Hands {
    ctx: egui::Context,
    st: State,
    shared: Shared,
    time: f64,
    at: Pos2,
    keys: Modifiers,
}

impl Hands {
    fn new() -> Self {
        let ctx = egui::Context::default();
        style(&ctx);
        let shared = Shared::new(Session::new(Comp::default()));
        let mut h = Hands { ctx, st: State::default(), shared, time: 0.0, at: pos2(5.0, 5.0), keys: Modifiers::NONE };
        h.frame(vec![]);
        h.frame(vec![]);
        h
    }

    fn frame(&mut self, events: Vec<Event>) -> Asked {
        self.time += 0.05;
        let events = std::iter::once(Event::ModifiersChanged(self.keys)).chain(events).collect();
        let input = egui::RawInput { screen_rect: Some(rect(0.0, 0.0, 1440.0, 868.0)), time: Some(self.time), events, ..Default::default() };
        let _ = self.ctx.run_ui(input, |ui| draw(ui, &mut self.st, &self.shared, &HashMap::new(), 60.0));
        self.st.asked()
    }

    fn place(&self, name: &str) -> Rect {
        let r = *self.st.targets.get(name).unwrap_or_else(|| panic!("{name} isn't on screen"));
        assert!(r.is_positive(), "{name} is out of sight");
        r
    }

    fn go(&mut self, p: Pos2) {
        self.at = p;
        self.frame(vec![Event::PointerMoved(p)]);
    }

    fn button(&mut self, button: PointerButton, pressed: bool) -> Asked {
        let e = Event::PointerButton { pos: self.at, button, pressed, modifiers: self.keys };
        self.frame(vec![e])
    }

    fn press(&mut self, name: &str) {
        let p = self.place(name).center();
        self.go(p);
        self.button(PointerButton::Primary, true);
    }

    fn let_go(&mut self) -> Asked {
        self.button(PointerButton::Primary, false)
    }

    fn click(&mut self, name: &str) {
        self.time += 1.0; // not a double click
        self.press(name);
        self.let_go();
        self.frame(vec![]);
    }

    fn menu(&mut self, name: &str, items: &[&str]) {
        let p = self.place(name).center();
        self.go(p);
        self.button(PointerButton::Secondary, true);
        self.button(PointerButton::Secondary, false);
        self.frame(vec![]);
        for i in items {
            self.frame(vec![]);
            self.click(&format!("menu:{i}"));
        }
    }

    fn drag(&mut self, from: &str, to: &str) {
        self.time += 1.0;
        let to = self.place(to).center();
        self.press(from);
        let a = self.at;
        (1..=5).for_each(|i| self.go(a + (to - a) * (i as f32 / 5.0)));
        self.let_go();
        self.frame(vec![]);
    }

    fn key(&mut self, key: Key, m: Modifiers) {
        self.keys = m;
        self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: m }]);
        self.keys = Modifiers::NONE;
        self.frame(vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: m }]);
    }

    fn see<T>(&self, f: impl FnOnce(&mut Session) -> T) -> T {
        f(&mut self.shared.show.lock().unwrap().session)
    }

    fn name_at(&self, l: usize, c: usize) -> Option<String> {
        self.see(|s| M::clip_at(&s.comp, s.comp.deck, l, c).map(|c| c.name.clone()))
    }

    fn plays(&self, l: usize) -> Option<usize> {
        self.see(|s| s.rt.layers[l].playing.as_ref().map(|p| p.col))
    }
}

#[test]
fn the_picture_plays_a_clip_and_the_name_previews_it() {
    let mut h = Hands::new();
    h.press("clip:1:2");
    assert_eq!(h.plays(1), Some(2), "a clip starts on the press, not on the release");
    h.let_go();
    assert_eq!(h.see(|s| (s.sel.clone(), s.preview.clone())), (Selection::Clip(1, 2), None));
    h.click("clip:0:3:name");
    assert_eq!(h.see(|s| s.preview.clone()), Some(Selection::Clip(0, 3)));
    assert_eq!(h.plays(0), None);
    h.click("layer:1:clear");
    assert_eq!(h.plays(1), None);
    h.click("column:1");
    assert_eq!([h.plays(0), h.plays(1), h.plays(2)], [Some(1); 3]);
    h.click("column:next");
    assert_eq!(h.plays(2), Some(2));
    h.click("layer:2:prev");
    assert_eq!(h.plays(2), Some(1));
    h.click("comp:clear");
    assert_eq!([h.plays(0), h.plays(1), h.plays(2)], [None; 3]);
}

#[test]
fn a_piano_clip_plays_while_it_is_held() {
    let mut h = Hands::new();
    h.menu("clip:0:0", &[]);
    h.see(|s| s.comp.decks[0].clips[0][0].as_mut().unwrap().trigger_style = "Piano".into());
    h.go(pos2(700.0, 860.0));
    h.press("clip:0:0");
    assert_eq!(h.plays(0), Some(0));
    h.go(pos2(700.0, 860.0));
    assert_eq!(h.plays(0), Some(0));
    h.let_go();
    assert_eq!(h.plays(0), None);
}

#[test]
fn buttons_and_faders_of_a_layer_and_undo() {
    let mut h = Hands::new();
    h.click("layer:2:bypass");
    h.click("layer:1:solo");
    h.click("layer:0:busA");
    h.click("comp:bypass");
    assert!(h.see(|s| s.comp.layers[2].bypass && s.comp.layers[1].solo && s.comp.layers[0].bus.as_deref() == Some("A") && s.comp.bypass));
    h.click("undo");
    h.key(Key::Z, Modifiers::COMMAND);
    assert!(h.see(|s| !s.comp.bypass && s.comp.layers[0].bus.is_none() && s.comp.layers[1].solo));
    h.key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    assert_eq!(h.see(|s| s.comp.layers[0].bus.clone()).as_deref(), Some("A"));

    h.time += 1.0;
    let r = h.place("layer:1:opacity");
    h.press("layer:1:opacity");
    assert!((h.see(|s| s.comp.layers[1].opacity) - 0.5).abs() < 0.02);
    h.go(r.center_top() + egui::vec2(0.0, r.height() * 0.25));
    h.let_go();
    assert!((h.see(|s| s.comp.layers[1].opacity) - 0.75).abs() < 0.02);
    h.click("undo");
    assert_eq!(h.see(|s| s.comp.layers[1].opacity), 1.0, "one drag is one step");
    for name in ["comp:master", "comp:speed", "layer:0:master", "layer:0:volume", "layer:0:transition", "xf:phase"] {
        h.click(name);
    }
    h.see(|s| {
        let l = &s.comp.layers[0];
        let near = |a: f64, b: f64| assert!((a - b).abs() < 0.03, "{a} should be {b}");
        near(s.comp.master, 0.5);
        near(s.comp.speed, 1.0);
        near(l.master, 0.5);
        near(l.volume, 0.5);
        near(l.transition.duration / 10.0, 0.5);
        near(s.comp.crossfader.phase, 0.0);
    });
    h.click("layer:0:blend");
    h.click("layer:0:blend=Burn");
    assert_eq!(h.see(|s| s.comp.layers[0].blend.clone()), "Burn");
}

#[test]
fn clips_are_dragged_copied_and_cleared() {
    let mut h = Hands::new();
    let (a, b) = (h.name_at(0, 0), h.name_at(2, 1));
    h.drag("clip:0:0:name", "clip:2:1");
    assert_eq!((h.name_at(0, 0), h.name_at(2, 1)), (b.clone(), a.clone()), "they swap");
    h.keys = Modifiers::ALT;
    h.drag("clip:2:1:name", "clip:2:7");
    h.keys = Modifiers::NONE;
    assert_eq!((h.name_at(2, 1), h.name_at(2, 7)), (a.clone(), a.clone()), "with alt it is copied");
    h.see(|s| {
        let d = &s.comp.decks[0].clips[2];
        assert_ne!(d[1].as_ref().unwrap().id, d[7].as_ref().unwrap().id);
    });

    // copy, paste with nothing on the system's clipboard, duplicate, delete
    h.click("clip:2:1:name");
    h.frame(vec![Event::Copy]);
    h.click("clip:1:8:name");
    h.st.paste = true;
    h.frame(vec![]);
    assert_eq!(h.name_at(1, 8), a);
    h.key(Key::D, Modifiers::COMMAND);
    assert_eq!(h.see(|s| s.comp.columns.len()), K::NUM_COLUMNS + 1, "no free slot after it: a new column");
    assert_eq!(h.name_at(1, 9), a);
    h.click("clip:0:1:name");
    h.keys = Modifiers::SHIFT;
    h.click("clip:0:2");
    h.keys = Modifiers::NONE;
    assert_eq!(h.plays(0), None, "adding to the selection doesn't play");
    h.key(Key::Backspace, Modifiers::NONE);
    assert_eq!([h.name_at(0, 1), h.name_at(0, 2)], [None, None]);
    h.key(Key::Z, Modifiers::COMMAND);
    assert!(h.name_at(0, 1).is_some() && h.name_at(0, 2).is_some());
}

#[test]
fn menus_change_layers_groups_columns_decks_and_clips() {
    let mut h = Hands::new();
    h.menu("clip:1:0:name", &["Persistent"]);
    assert!(h.see(|s| s.comp.persistent.len() == 1));
    h.menu("clip:0:8", &["Rings"]);
    assert_eq!(h.name_at(0, 8).as_deref(), Some("Rings"));
    h.menu("layer:0:select", &["Insert layer above"]);
    assert_eq!(h.see(|s| s.comp.layers.len()), 4);
    h.menu("layer:1:select", &["Remove layer"]);
    h.menu("column:0", &["Remove column"]);
    assert_eq!(h.see(|s| (s.comp.layers.len(), s.comp.columns.len())), (3, 8));

    h.menu("layer:1:select", &["Group", "New group"]);
    h.menu("clip:0:2:name", &["Color", "Red"]);
    assert!(h.see(|s| s.comp.decks[0].clips[0][2].as_ref().unwrap().color.is_some()));
    let inside = h.see(|s| M::group_members(&s.comp, &s.comp.groups[0].id));
    h.click("group:0:column:0");
    assert_eq!((0..3).filter(|l| h.plays(*l).is_some()).collect::<Vec<_>>(), inside);
    h.click("group:0:bypass");
    h.click("group:0:solo");
    h.click("group:0:busB");
    h.click("group:0:select");
    assert!(h.see(|s| s.comp.groups[0].bypass && s.comp.groups[0].solo && s.comp.groups[0].bus.is_some() && matches!(s.sel, Selection::Group(_))));
    h.menu("group:0:select", &["Ungroup (keep the layers)"]);
    assert!(h.see(|s| s.comp.groups.is_empty() && s.comp.layers.len() == 3 && s.sel == Selection::Layer(0)));

    h.click("deck:1");
    assert_eq!(h.see(|s| s.comp.deck), 1);
    h.menu("deck:1", &["Duplicate"]);
    h.menu("deck:0", &["Delete deck"]);
    assert_eq!(h.see(|s| (s.comp.deck, s.comp.decks.iter().map(|d| d.name.clone()).collect::<Vec<_>>())), (0, ["Audio Visual", "Audio Visual copy", "Generators", "Wire"].map(String::from).to_vec()));
}

#[test]
fn a_layer_is_put_in_another_place_and_renamed() {
    let mut h = Hands::new();
    let ids = |h: &Hands| h.see(|s| s.comp.layers.iter().map(|l| l.id.clone()).collect::<Vec<_>>());
    let before = ids(&h);
    h.drag("layer:0:select", "layer:2:select");
    assert_eq!(ids(&h), [&before[1], &before[2], &before[0]].map(Clone::clone));
    h.time += 1.0;
    h.press("layer:1:select");
    h.let_go();
    h.press("layer:1:select");
    h.let_go();
    h.frame(vec![]);
    h.frame(vec![Event::Text("Lights".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.see(|s| s.comp.layers[1].name.clone()), "Lights");
}

#[test]
fn tempo_and_crossfader() {
    let mut h = Hands::new();
    let bpm = |h: &Hands| h.see(|s| s.comp.tempo.bpm);
    let was = bpm(&h);
    h.click("tempo:double");
    h.click("tempo:minus");
    assert_eq!(bpm(&h), was * 2.0 - 1.0);
    h.click("tempo:bpm");
    h.frame(vec![Event::Text("174,5".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(bpm(&h), 174.5);
    h.press("tempo:push");
    assert_eq!(h.see(|s| s.rt.nudge), 1.0);
    h.let_go();
    assert_eq!(h.see(|s| s.rt.nudge), 0.0);
    h.click("tempo:pause");
    assert!(h.see(|s| s.rt.paused));
    for _ in 0..4 {
        h.press("tempo:tap");
        h.let_go();
        h.time += 0.5 - 0.15;
    }
    assert!((bpm(&h) - 120.0).abs() < 1.0, "tapped twice a second: {}", bpm(&h));
    h.click("comp:beatsnap");
    h.click("comp:beatsnap=1 Bar");
    assert_eq!(h.see(|s| s.comp.beat_snap.clone()), "1 Bar");
}

// ---------- panels ----------
impl Hands {
    /// Turn the wheel over a panel until something in it is in view.
    fn reveal(&mut self, name: &str) {
        for _ in 0..200 {
            let r = *self.st.targets.get(name).unwrap_or_else(|| panic!("{name} isn't in a panel"));
            if r.height() > 10.0 {
                // the list may still be gliding
                let mut last = r;
                loop {
                    self.frame(vec![]);
                    if std::mem::replace(&mut last, self.st.targets[name]) == last {
                        return;
                    }
                }
            }
            self.at = pos2(r.center().x, 700.0);
            let by = if r.center().y > 700.0 { -60.0 } else { 60.0 };
            self.frame(vec![Event::PointerMoved(self.at), Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, by), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: self.keys }]);
            (0..8).for_each(|_| drop(self.frame(vec![])));
        }
        panic!("{name} doesn't come into view");
    }

    fn hit(&mut self, name: &str) {
        self.reveal(name);
        self.click(name);
        self.frame(vec![]);
    }

    fn choose(&mut self, name: &str, what: &str) {
        self.hit(name);
        self.click(&format!("{name}={what}"));
        self.frame(vec![]);
    }

    fn type_in(&mut self, name: &str, text: &str) {
        self.hit(name);
        self.key(Key::A, Modifiers::COMMAND);
        self.frame(vec![Event::Text(text.into())]);
        self.key(Key::Enter, Modifiers::NONE);
        self.frame(vec![]);
    }

    fn json(&self) -> serde_json::Value {
        let outputs = self.st.window == Some(menu::Win::Advanced);
        self.see(|s| if outputs { serde_json::to_value(&s.screens) } else { serde_json::to_value(&s.comp) }.unwrap())
    }
}

/// Where two shows differ, as "layers.0.opacity".
fn differ(a: &serde_json::Value, b: &serde_json::Value, at: &str, out: &mut Vec<String>) {
    use serde_json::Value::{Array, Object};
    match (a, b) {
        (Object(x), Object(y)) => {
            let keys: BTreeSet<_> = x.keys().chain(y.keys()).collect();
            keys.into_iter().for_each(|k| differ(a.get(k).unwrap_or(&serde_json::Value::Null), b.get(k).unwrap_or(&serde_json::Value::Null), &format!("{at}.{k}"), out));
        }
        (Array(x), Array(y)) if x.len() == y.len() => x.iter().zip(y).enumerate().for_each(|(i, (x, y))| differ(x, y, &format!("{at}.{i}"), out)),
        // 0 and 0.0 are the same number
        _ if a != b && (a.as_f64().is_none() || a.as_f64() != b.as_f64()) => out.push(at.trim_start_matches('.').into()),
        _ => {}
    }
}

/// Press − (or + where it is at its lowest) twice on every number in view: each has to change one value in the
/// show, twice the same one, so what it shows is also what it sets.
fn numbers(h: &mut Hands, panel: &str) -> BTreeMap<String, String> {
    let mut names: Vec<String> = h.st.targets.keys().filter(|k| k.starts_with(panel)).filter_map(|k| k.strip_suffix(":−").map(Into::into)).collect();
    names.sort();
    let mut all = BTreeMap::new();
    for name in names {
        let mut seen = vec![];
        for sign in ["−", "+"] {
            seen = (0..2)
                .map(|_| {
                    let before = h.json();
                    h.hit(&format!("{name}:{sign}"));
                    let mut d = vec![];
                    differ(&before, &h.json(), "", &mut d);
                    d
                })
                .collect();
            // the first press may only write down a value that the file left out
            if !seen[1].is_empty() {
                break;
            }
        }
        assert!(seen[0].len() == 1 && seen[0] == seen[1], "{name} changes {seen:?}");
        assert_eq!(all.insert(seen[0][0].clone(), name.clone()), None, "{} is set twice", seen[0][0]);
    }
    all
}

fn has(all: &BTreeMap<String, String>, list: &[(&str, &str)]) {
    for (path, name) in list {
        assert_eq!(all.get(*path).map(|s| &**s), Some(*name), "{path} in {all:#?}");
    }
}

#[test]
fn every_number_in_the_panels_sets_what_it_shows() {
    let mut h = Hands::new();
    let c = numbers(&mut h, "panel:comp:");
    has(&c, &[("master", "panel:comp:Composition:Master"), ("speed", "panel:comp:Composition:Speed"), ("volume", "panel:comp:Composition:Volume"), ("crossfader.phase", "panel:comp:Crossfader:Phase"), ("dashboard.7.value", "panel:comp:Dashboard:7:Trails")]);
    assert_eq!(c.len(), 4 + 8);

    h.see(|s| {
        M::set_layer_group(&mut s.comp, &mut s.rt, 1, M::GroupChoice::New, &Default::default());
        s.comp.layers[0].effects = vec![crate::rules::types::Effect::new("Mirror"), crate::rules::types::Effect::new("Blur")];
        s.comp.layers[0].dashboard = Some(crate::rules::types::new_dashboard());
    });
    (0..3).for_each(|_| drop(h.frame(vec![])));
    h.click("group:0:select");
    h.frame(vec![]);
    let g = numbers(&mut h, "panel:group:");
    has(&g, &[("groups.0.speed", "panel:group:Group:Speed"), ("groups.0.transform.scale", "panel:group:Transform:Scale"), ("groups.0.transform.ay", "panel:group:Transform:Anchor Y"), ("groups.0.opacity", "panel:group:Group:Video Opacity")]);
    assert_eq!(g.len(), 4 + 6);

    h.click("layer:0:select");
    h.frame(vec![]);
    let l = numbers(&mut h, "panel:layer:");
    let layer = |k: &str| format!("layers.0.{k}");
    for (path, name) in [("master", "Layer:Master"), ("opacity", "Layer:Video Opacity"), ("volume", "Layer:Volume"), ("transform.scale", "Transform:Scale"), ("transform.x", "Transform:Position X"), ("transform.y", "Transform:Position Y"), ("transform.rotation", "Transform:Rotation"), ("transform.ax", "Transform:Anchor X"), ("transition.duration", "Transition:Duration"), ("dashboard.3.value", "Dashboard:3:Link 4"), ("effects.0.mix", "Effects:0:Opacity"), ("effects.0.values.3", "Effects:0:Flip X"), ("effects.1.values.2", "Effects:1:Blur Y Distance")] {
        assert_eq!(l.get(&layer(path)), Some(&format!("panel:layer:{name}")));
    }
    assert_eq!(l.len(), 3 + 6 + 1 + 8 + 5 + 4);

    // a clip: a generator, both kinds of text, a video with its sound
    h.click("clip:0:0:name");
    h.frame(vec![]);
    let count = |h: &mut Hands| {
        h.frame(vec![]);
        h.frame(vec![]);
        let n = numbers(h, "clip:");
        assert!(n.keys().all(|k| k.starts_with("decks.0.clips.0.0.")), "{n:#?}");
        n.into_iter().map(|(k, v)| (k.trim_start_matches("decks.0.clips.0.0.").to_string(), v)).collect::<BTreeMap<_, _>>()
    };
    let gen = count(&mut h);
    has(&gen, &[("source.hue", "clip:Source:Colour"), ("source.scale", "clip:Source:Scale"), ("transform.scale", "clip:Transform:Scale"), ("transform.opacity", "clip:Transform:Opacity"), ("speed", "clip:Transport:Speed"), ("duration", "clip:Transport:Duration"), ("autopilotLoops", "clip:Triggering:Autopilot loops")]);
    assert_eq!(gen.len(), 3 + 2 + 7);
    h.see(|s| {
        let c = s.comp.decks[0].clips[0][0].as_mut().unwrap();
        c.source = crate::rules::text::new_source("animator");
        c.source.set("text", "a\nb\nc\nd");
        c.transport = "BPM Sync".into();
    });
    let text = count(&mut h);
    has(&text, &[("beats", "clip:Transport:Beats"), ("source.size", "clip:Source:Size"), ("source.posY", "clip:Source:Position Y"), ("source.glowOut", "clip:Source:Glow Out"), ("source.line", "clip:Text animation:Text Line"), ("source.scale", "clip:Text animation:Scale"), ("source.aPosY", "clip:Text animation:Animated Y"), ("source.anchorX", "clip:Text animation:Anchor X")]);
    assert_eq!(text.len(), 2 + 8 + 9 + 7);
    h.see(|s| {
        let c = s.comp.decks[0].clips[0][0].as_mut().unwrap();
        c.source = crate::rules::types::Source::new(serde_json::json!({ "type": "video", "path": "/a/b.mov" }));
        c.audio_effects = vec![crate::rules::types::AudioEffect::new("Delay")];
    });
    let video = count(&mut h);
    has(&video, &[("volume", "clip:Audio:Volume"), ("audio.pan", "clip:Audio:Pan"), ("audioEffects.0.values.1", "clip:Audio effects:0:Feedback")]);
}

#[test]
fn a_number_is_typed_dragged_reset_and_undone() {
    let mut h = Hands::new();
    h.click("layer:1:select");
    h.frame(vec![]);
    let (row, scale) = ("panel:layer:Transform:Scale", |h: &Hands| h.see(|s| s.comp.layers[1].transform.scale));
    h.type_in(&format!("{row}:value"), "250 %");
    assert_eq!(scale(&h), 2.5);
    h.type_in(&format!("{row}:value"), "9000");
    assert_eq!(scale(&h), 4.0, "not outside the range");
    h.hit(&format!("{row}:value"));
    h.frame(vec![Event::Text("7".into())]);
    h.key(Key::Backspace, Modifiers::NONE);
    h.key(Key::Escape, Modifiers::NONE);
    h.frame(vec![]);
    assert_eq!(scale(&h), 4.0, "Escape leaves it");
    assert_eq!(h.name_at(1, 0).is_some(), true);
    h.hit(row);
    assert!((scale(&h) - 2.0).abs() < 0.06);
    h.menu(&format!("{row}:label"), &["Reset Scale"]);
    assert_eq!(scale(&h), 1.0);
    h.key(Key::Z, Modifiers::COMMAND);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(scale(&h), 4.0);
    h.key(Key::Z, Modifiers::COMMAND);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(scale(&h), 1.0);
}

#[test]
fn choices_checks_words_and_sizes() {
    let mut h = Hands::new();
    h.choose("panel:comp:Composition:Trigger Style", "Toggle");
    h.hit("panel:comp:Composition:Bypass");
    h.choose("panel:comp:Composition:Size", "1920 × 1080");
    h.type_in("panel:comp:Composition:Width / Height=height", "1200");
    h.choose("panel:comp:Composition:Frame Rate", "30 fps");
    h.choose("panel:comp:Composition:Bit Depth", "16 bits per channel");
    h.choose("panel:comp:Autopilot:Target", "Play Next Column");
    h.choose("panel:comp:Autopilot:Next after", "Longest Clip");
    h.see(|s| {
        let c = &s.comp;
        assert_eq!((c.trigger_style.as_str(), c.bypass, c.width, c.height, c.bit_depth), ("Toggle", true, 1920.0, 1200.0, 16));
        assert_eq!((c.frame_rate.as_f64(), c.autopilot.target.as_str(), c.autopilot.duration.as_str()), (Some(30.0), "Play Next Column", "Longest Clip"));
    });

    // typing in a text field is one step to undo, and its keys don't reach the clips
    h.click("clip:0:0:name");
    h.frame(vec![]);
    let steps = h.st.undo.len();
    let name = h.name_at(0, 0).unwrap();
    h.hit("clip:Source:Name");
    h.key(Key::A, Modifiers::COMMAND);
    h.frame(vec![Event::Text("Bi".into())]);
    h.frame(vec![Event::Text("gx".into())]);
    h.key(Key::Backspace, Modifiers::NONE);
    assert_eq!((h.name_at(0, 0).as_deref(), h.st.undo.len()), (Some("Big"), steps + 1));
    h.click("comp:select");
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.name_at(0, 0), Some(name));

    h.click("clip:0:0:name");
    h.frame(vec![]);
    h.choose("clip:Source:Generator", "Tunnel");
    h.hit("clip:Video:Channels=G");
    h.choose("clip:Triggering:Autopilot", "Play Specific Clip");
    let other = h.name_at(0, 2).unwrap();
    h.choose("clip:Triggering:Then play", &other);
    h.see(|s| {
        let row = &s.comp.decks[0].clips[0];
        let c = row[0].as_ref().unwrap();
        assert_eq!((c.source.str("gen"), c.video.g, c.video.r), ("Tunnel", false, true));
        assert_eq!(c.autopilot_clip_id, row[2].as_ref().map(|c| c.id.clone()));
    });
    h.hit("clip:Transport:fold");
    h.frame(vec![]);
    assert!(!h.st.targets.contains_key("clip:Transport:Speed"));
}

#[test]
fn the_timeline_and_the_cue_points() {
    let mut h = Hands::new();
    h.click("clip:0:0:name");
    h.frame(vec![]);
    h.click("clip:timeline");
    assert!((h.shared.show.lock().unwrap().preview_at.pos - 0.5).abs() < 0.01, "it isn't playing: the preview moves");
    h.hit("clip:cue:2:set");
    h.press("clip:0:0");
    h.let_go();
    h.click("clip:timeline");
    let pos = |h: &Hands| h.see(|s| s.rt.layers[0].playing.as_ref().unwrap().pos);
    assert!((pos(&h) - 0.5).abs() < 0.01);
    let r = h.place("clip:timeline");
    h.time += 1.0;
    h.press("clip:out");
    h.go(pos2(r.left() + r.width() * 0.75, r.center().y));
    h.let_go();
    h.see(|s| assert!((s.comp.decks[0].clips[0][0].as_ref().unwrap().out_point - 0.75).abs() < 0.01));
    h.see(|s| s.rt.layers[0].playing.as_mut().unwrap().pos = 0.1);
    h.click("clip:cue:2");
    assert!((pos(&h) - 0.5).abs() < 0.01);
    h.menu("clip:cue:2", &[]);
    assert!(h.see(|s| s.comp.decks[0].clips[0][0].as_ref().unwrap().cues[2].is_none()));
    h.click("clip:Transport:Play=stop");
    assert_eq!(h.plays(0), None);
}

#[test]
fn effects_are_added_dropped_moved_and_removed() {
    let mut h = Hands::new();
    h.click("layer:0:select");
    h.frame(vec![]);
    let fx = |h: &Hands| h.see(|s| s.comp.layers[0].effects.iter().map(|e| e.kind.clone()).collect::<Vec<_>>());
    h.choose("panel:layer:Effects:add", "Bloom");
    h.reveal("browser:Blur");
    h.drag("browser:Blur", "layer:0:select");
    h.drag("browser:Colorize", "clip:1:0");
    h.drag("browser:Colorize", "comp:select");
    assert_eq!(fx(&h), ["Bloom", "Blur"]);
    assert!(h.see(|s| s.comp.effects.len() == 1 && s.comp.decks[0].clips[1][0].as_ref().unwrap().effects.len() == 1));
    h.time += 1.0;
    h.reveal("browser:Flip");
    for _ in 0..2 {
        h.press("browser:Flip");
        h.let_go();
    }
    h.frame(vec![]);
    assert_eq!(fx(&h), ["Bloom", "Blur", "Flip"], "a double click adds it to what is selected");
    h.hit("panel:layer:Effects:0:title"); // folded, so all three are in view
    h.hit("panel:layer:Effects:1:title");
    h.reveal("panel:layer:Effects:2:title");
    h.drag("panel:layer:Effects:2:title", "panel:layer:Effects:0:title");
    assert_eq!(fx(&h), ["Flip", "Bloom", "Blur"]);
    h.hit("panel:layer:Effects:0:down");
    h.hit("panel:layer:Effects:1:bypass");
    assert!(h.see(|s| s.comp.layers[0].effects[1].kind == "Flip" && s.comp.layers[0].effects[1].bypass));
    h.hit("panel:layer:Effects:0:remove");
    assert_eq!(fx(&h), ["Flip", "Blur"]);

    // a preset called Default is what a new effect starts with
    h.see(|s| s.comp.layers[0].effects[1].values[0] = 0.77);
    h.hit("panel:layer:Effects:1:presets");
    h.click("menu:Save as default");
    h.choose("panel:layer:Effects:add", "Blur");
    assert_eq!(h.see(|s| s.comp.layers[0].effects[2].values[0]), 0.77);
}

#[test]
fn a_parameter_is_animated_and_follows_a_dial() {
    let mut h = Hands::new();
    h.click("layer:0:select");
    h.frame(vec![]);
    let row = "panel:layer:Layer:Video Opacity";
    h.hit(&format!("{row}:animate"));
    h.frame(vec![]);
    h.choose("anim::Driven by", "Timeline");
    let anim = |h: &Hands| h.see(|s| s.comp.layers[0].anims.as_ref().and_then(|a| a.get("opacity")).cloned());
    assert_eq!(anim(&h).unwrap().mode, "timeline");
    // a point in the envelope: added, moved, removed
    let r = h.place("anim:envelope");
    h.time += 1.0;
    h.press("anim:envelope");
    h.go(pos2(r.center().x, r.top() + 8.0));
    h.let_go();
    h.frame(vec![]);
    let p = anim(&h).unwrap().env.points;
    assert!(p.len() == 3 && (p[1].x - 0.5).abs() < 0.01 && p[1].y > 0.99, "{p:?}");
    h.button(PointerButton::Secondary, true);
    h.button(PointerButton::Secondary, false);
    h.frame(vec![]);
    assert_eq!(anim(&h).unwrap().env.points.len(), 2);
    h.click("anim:shape");
    h.click("anim:shape=Square");
    assert_eq!(anim(&h).unwrap().env, crate::rules::envelope::preset("Square"));

    // the engine animates it: the row shows the moving value, the show keeps the resting one
    h.see(|s| {
        crate::rules::anim::apply(&mut s.comp, &mut s.rt, Default::default(), 0.0, None);
        crate::rules::anim::restore(&mut s.comp, &mut s.rt);
        let id = s.comp.layers[0].id.clone();
        assert_eq!((s.rt.moving.get(&(id, "opacity".into())), s.comp.layers[0].opacity), (Some(&1.0), 1.0));
    });
    h.click("anim:remove");
    h.frame(vec![]);
    assert!(anim(&h).is_none() && h.st.anim.is_none());

    // its name dropped on a dial of the layer's own dashboard
    h.hit("panel:layer:Dashboard:Add");
    h.see(|s| s.comp.layers[0].transform.x = 5.0);
    h.st.folded.insert("Transition".into());
    h.st.folded.insert("Autopilot".into());
    h.st.folded.insert("Triggering".into());
    h.st.folded.insert("Mask".into());
    h.st.folded.insert("Layer".into());
    h.frame(vec![]);
    h.reveal("panel:layer:Dashboard:2:Link 3");
    h.reveal("panel:layer:Transform:Rotation:label");
    h.drag("panel:layer:Transform:Rotation:label", "panel:layer:Dashboard:0:Link 1");
    h.see(|s| {
        let l = &s.comp.layers[0];
        let a = &l.anims.as_ref().unwrap()["transform.rotation"];
        assert_eq!((a.mode.as_str(), a.link, a.dash_id.as_deref(), a.min, a.max), ("dashboard", 0, Some(l.id.as_str()), -180.0, 180.0));
        assert_eq!(l.dashboard.as_ref().unwrap()[0].name, "Rotation");
    });
}

#[test]
fn sources_go_into_slots() {
    let mut h = Hands::new();
    h.click("browser:Sources");
    h.frame(vec![]);
    h.drag("browser:Spinner", "clip:2:8");
    assert_eq!(h.name_at(2, 8).as_deref(), Some("Spinner"));
    h.click("layer:1:select");
    h.reveal("browser:Layer Router: Layer 1");
    h.time += 1.0;
    for _ in 0..2 {
        h.press("browser:Layer Router: Layer 1");
        h.let_go();
    }
    h.frame(vec![]);
    let (l, c) = h.see(|s| if let Selection::Clip(l, c) = s.sel { (l, c) } else { panic!("{:?}", s.sel) });
    assert_eq!((l, h.name_at(l, c).as_deref()), (1, Some("Router Layer 1")));
    h.frame(vec![]);
    h.choose("clip:Source:Input", "Layer: Layer 3");
    h.see(|s| assert_eq!(s.comp.decks[0].clips[l][c].as_ref().unwrap().source.str("layer"), s.comp.layers[2].id));
}

// ---------- shows, files, preferences ----------
use crate::files::{tests::Folder, Store};

impl Hands {
    fn tap_key(&mut self, code: &str, down: bool) {
        self.st.keys.push(learn::Key { code: code.into(), down, shift: self.keys.shift, alt: false, command: self.keys.command });
        self.frame(vec![]);
    }

    fn learned(&self, kind: Kind) -> Vec<crate::rules::shortcuts::Binding> {
        self.see(|s| s.settings.shortcuts.of(kind).to_vec())
    }

    /// A window whose preferences and shows are in a folder of its own.
    fn at(dir: &Folder) -> Self {
        let store = Store { dir: Some(dir.0.clone()) };
        let (session, st) = start(store, None);
        let mut h = Hands::new();
        h.st = st;
        h.shared.show.lock().unwrap().session = session;
        h.settle();
        h
    }

    /// Wait for the disk.
    fn settle(&mut self) {
        for _ in 0..2000 {
            self.frame(vec![]);
            if self.st.jobs.open == 0 {
                self.frame(vec![]);
                self.frame(vec![]);
                if self.st.jobs.open == 0 {
                    return;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("a job doesn't end");
    }

    fn bar(&mut self, menu: &str, item: &str) {
        self.click(&format!("bar:{menu}"));
        self.frame(vec![]);
        self.click(&format!("menu:{item}"));
        self.settle();
    }

    fn twice(&mut self, name: &str) {
        self.time += 1.0;
        for _ in 0..2 {
            self.press(name);
            self.let_go();
        }
        self.settle();
    }

    /// Close the app as the main program does.
    fn end(mut self) {
        let show = self.shared.show.lock().unwrap();
        finish(&show.session, &mut self.st);
    }

    fn name(&self) -> String {
        self.see(|s| s.comp.name.clone())
    }

    fn rename_show(&mut self, name: &str) {
        self.see(|s| s.comp.name = name.into());
        self.time += 1.0;
        self.settle();
    }
}

#[test]
fn a_show_is_saved_opened_and_asked_about() {
    let dir = Folder::new();
    let mut h = Hands::at(&dir);
    assert!(!h.st.dirty);
    h.rename_show("First");
    assert!(h.st.dirty);
    h.key(Key::S, Modifiers::COMMAND);
    h.settle();
    h.time += 1.0;
    h.settle();
    assert!(!h.st.dirty && h.st.told.0.starts_with("Saved to"), "{:?}", h.st.told);

    // Save As, with the name typed
    h.bar("Composition", "Save As…");
    h.key(Key::A, Modifiers::COMMAND);
    h.frame(vec![Event::Text("Second".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    h.settle();
    assert_eq!((h.name(), h.st.ask.is_none()), ("Second".into(), true));

    // another show with this name isn't replaced without asking
    h.rename_show("First");
    h.see(|s| s.comp.master = 0.5);
    h.key(Key::S, Modifiers::COMMAND);
    h.settle();
    h.click("ask:Cancel");
    h.settle();
    assert_eq!(h.st.store.load_show("First").unwrap()["master"], 1.0);

    // opening asks about the changes; Cancel keeps them, Don't Save drops them
    h.click("browser:Compositions");
    h.settle();
    h.twice("show:Second");
    h.click("ask:Cancel");
    h.settle();
    assert_eq!(h.see(|s| s.comp.master), 0.5);
    h.twice("show:Second");
    h.click("ask:Don't Save");
    h.settle();
    assert_eq!((h.name(), h.see(|s| s.comp.master), h.st.undo.len()), ("Second".into(), 1.0, 0));

    // Save in the question saves first and then goes on
    h.see(|s| s.comp.master = 0.25);
    h.key(Key::N, Modifiers::COMMAND);
    h.settle();
    h.click("ask:Save");
    h.settle();
    assert_ne!(h.name(), "Second");
    assert_eq!(h.st.store.load_show("Second").unwrap()["master"], 0.25);
    assert_eq!(h.see(|s| s.comp.decks[0].clips.iter().flatten().flatten().count()), 0);

    // deleting asks too
    h.menu("show:First", &["Delete…"]);
    h.click("ask:Delete");
    h.settle();
    assert!(!h.st.store.has("First") && h.st.store.has("Second"));
}

#[test]
fn saving_from_the_question_doesnt_replace_another_show() {
    let dir = Folder::new();
    let mut h = Hands::at(&dir);
    h.st.store.save_show("Taken", &serde_json::json!({ "name": "Taken" })).unwrap();
    h.rename_show("Taken");
    h.key(Key::N, Modifiers::COMMAND);
    h.click("ask:Save");
    h.settle();
    assert_eq!(h.name(), "Taken", "it waits for the second question");
    h.click("ask:Replace");
    h.settle();
    assert_ne!(h.name(), "Taken");
    assert!(h.st.store.load_show("Taken").unwrap()["layers"].is_array());
}

#[test]
fn unsaved_work_comes_back_and_the_last_show_is_opened() {
    let dir = Folder::new();
    let mut h = Hands::at(&dir);
    h.rename_show("Tour");
    h.key(Key::S, Modifiers::COMMAND);
    h.settle();
    h.time += 1.0;
    h.settle();
    h.end();
    let mut h = Hands::at(&dir);
    assert_eq!((h.name(), h.st.dirty), ("Tour".into(), false));

    // a crash half a minute after a change
    h.see(|s| s.comp.master = 0.3);
    h.time += 31.0;
    h.settle();
    drop(h);
    let mut h = Hands::at(&dir);
    h.time += 1.0;
    h.settle();
    assert_eq!((h.see(|s| s.comp.master), h.st.dirty), (0.3, true));

    // the window is closed: it asks, and Don't Save means it
    h.st.close = true;
    assert!(!h.frame(vec![]).quit);
    h.settle(); // the box finds its place in the first frames
    h.click_quits("ask:Don't Save");
    h.end();
    let h = Hands::at(&dir);
    assert_eq!((h.name(), h.see(|s| s.comp.master)), ("Tour".into(), 1.0));
    h.see(|s| s.comp.master = 0.6);
    h.end(); // ended from outside, without a question
    assert_eq!(Hands::at(&dir).see(|s| s.comp.master), 0.6);
}

impl Hands {
    fn click_quits(&mut self, name: &str) {
        self.time += 1.0;
        self.press(name);
        let quit = self.let_go().quit || (0..3).any(|_| self.frame(vec![]).quit);
        assert!(quit, "the app stays open");
    }
}

#[test]
fn preferences_are_kept_and_used() {
    let dir = Folder::new();
    dir.file("Preferences/settings.json", r#"{"defaultBlend":"Screen","osc":{"in":true}}"#);
    let mut h = Hands::at(&dir);
    h.key(Key::Comma, Modifiers::COMMAND);
    h.frame(vec![]);
    let steps = h.st.undo.len();
    h.click("prefs:Defaults");
    h.frame(vec![]);
    for (row, v) in [("New clips:Transport", "BPM Sync"), ("New clips:Play Mode", "Bounce")] {
        h.click(&format!("prefs:{row}"));
        h.click(&format!("prefs:{row}={v}"));
        h.frame(vec![]);
    }
    h.click("prefs:Interface");
    h.frame(vec![]);
    h.click("prefs:Interface:Crossfader");
    h.click("prefs:Interface:Transition");
    assert_eq!(h.st.undo.len(), steps, "a preference isn't a step to undo");
    h.click("window:close");
    h.frame(vec![]);
    assert!(h.st.window.is_none() && !h.st.targets.contains_key("xf:phase") && !h.st.targets.contains_key("layer:0:transition"));
    h.key(Key::L, Modifiers::COMMAND);
    assert_eq!(h.see(|s| s.comp.layers.last().unwrap().blend.clone()), "Screen");
    h.click("browser:Sources");
    h.frame(vec![]);
    h.drag("browser:Spinner", "clip:2:8");
    h.see(|s| {
        let c = s.comp.decks[0].clips[2][8].as_ref().unwrap();
        assert_eq!((c.transport.as_str(), c.play_mode.as_str()), ("BPM Sync", "Bounce"));
        s.settings.fx_presets.entry("Blur".into()).or_default().insert("Default".into(), vec![0.9]);
    });
    h.time += 1.0;
    h.settle();
    h.time += 1.0;
    h.settle();
    let h = Hands::at(&dir);
    h.see(|s| {
        assert_eq!((s.settings.default_play_mode.as_str(), s.settings.show_crossfader), ("Bounce", false));
        assert_eq!((s.settings.fx_presets["Blur"]["Default"][0], s.settings.osc.input), (0.9, true));
    });
}

#[test]
fn files_come_from_the_list_the_dialog_and_other_apps() {
    let dir = Folder::new();
    let (a, b, s) = (dir.file("m/a.mov", "a"), dir.file("m/b.png", "b"), dir.file("m/s.wav", "s"));
    ["1", "2", "10"].iter().for_each(|n| drop(dir.file(&format!("m/run/f{n}.png"), "")));
    let mut h = Hands::at(&dir);
    h.st.folder = dir.0.clone();
    h.st.entries = Some(crate::files::list(&dir.0));
    h.click("browser:Files");
    h.frame(vec![]);
    h.click("file:m");
    h.settle();
    h.drag("file:a.mov", "clip:0:7");
    h.settle();
    assert_eq!(h.name_at(0, 7).as_deref(), Some("a"));
    // a sound joins the clip it is dropped on
    h.drag("file:s.wav", "clip:0:7");
    h.settle();
    assert_eq!(h.see(|x| x.comp.decks[0].clips[0][7].as_ref().unwrap().audio.path.clone()), Some(s.clone()));
    h.click("clip:1:7:name");
    h.twice("file:b.png");
    assert_eq!(h.name_at(1, 7).as_deref(), Some("b"));
    h.click("clip:2:7:name");
    h.menu("file:run", &["Load as image sequence"]);
    h.settle();
    h.see(|x| assert!(x.comp.decks[0].clips[2][7].as_ref().unwrap().source.0["files"][1].as_str().unwrap().ends_with("f2.png")));
    h.click("files:up");
    h.settle();
    assert!(h.st.targets.contains_key("file:m"));

    // from the Finder: where the pointer is; columns are added when there are too few
    let columns = h.see(|x| x.comp.columns.len());
    let to = h.place("clip:0:8").center();
    h.st.dropped = vec![a.clone().into(), b.clone().into()];
    h.go(to);
    h.settle();
    assert_eq!((h.name_at(0, 8).as_deref(), h.name_at(0, 9).as_deref()), (Some("a"), Some("b")));
    assert_eq!(h.see(|x| x.comp.columns.len()), columns + 1);
    // beside the grid: into the selected slot
    h.click("clip:1:8:name");
    h.st.dropped = vec![a.clone().into()];
    h.go(pos2(100.0, 800.0));
    h.settle();
    assert_eq!(h.name_at(1, 8).as_deref(), Some("a"));
    h.st.dropped = vec![dir.0.join("notes.txt")];
    h.settle();
    assert!(h.st.told.0.starts_with("Only video"));

    // chosen in the dialog
    h.st.choose = vec![b.into()];
    h.menu("clip:2:8", &["Open files…"]);
    h.settle();
    assert_eq!(h.name_at(2, 8).as_deref(), Some("b"));
}

#[test]
fn missing_files_are_reconnected_replaced_and_collected() {
    let dir = Folder::new();
    let (a, b) = (dir.file("new/loops/a.mov", "a"), dir.file("new/b.wav", "b"));
    let mut h = Hands::at(&dir);
    h.see(|s| {
        let video = |p: &str| Some(Clip::new(crate::rules::types::Source::new(serde_json::json!({ "type": "video", "path": p })), None));
        s.comp.decks[0].clips[0][0] = video("/gone/loops/a.mov");
        s.comp.decks[0].clips[0][0].as_mut().unwrap().audio.path = Some("/gone/b.wav".into());
        s.comp.decks[1].clips[0][0] = video("/gone/loops/a.mov");
        s.comp.decks[1].clips[1][0] = video("/gone/c.mov");
    });
    h.shared.show.lock().unwrap().files.insert(a.clone(), None);
    let paths = |h: &Hands| h.see(|s| media::items(&s.comp).into_iter().map(|i| i.path).collect::<Vec<_>>());
    h.bar("Composition", "Media Manager…");
    assert_eq!(h.st.there.values().filter(|t| !**t).count(), 3);
    h.st.choose = vec![dir.0.join("new")];
    h.click("media:Reconnect…");
    h.settle();
    assert_eq!(paths(&h), [a.clone(), b.clone(), a.clone(), "/gone/c.mov".into()]);
    assert!(h.st.told.0.contains("Found 2 of 3"), "{:?}", h.st.told);
    assert!(!h.shared.show.lock().unwrap().files.contains_key(&a), "the engine looks at the file again");

    let c = dir.file("other.mov", "c");
    h.st.choose = vec![c.clone().into()];
    h.click("media:3:Replace…");
    h.settle();
    assert_eq!(paths(&h)[3], c);
    h.st.choose = vec![dir.0.join("all")];
    h.click("media:Collect Media…");
    h.settle();
    let all = dir.0.join("all");
    assert!(paths(&h).iter().all(|p| std::path::Path::new(p).parent() == Some(&*all)), "{:?}", paths(&h));
    h.key(Key::Escape, Modifiers::NONE);
    assert!(h.st.window.is_none());
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(paths(&h)[3], c);
}

#[test]
fn the_menus_at_the_top() {
    let mut h = Hands::new();
    h.st.displays = vec![Display { name: "Beamer".into(), size: (1920, 1080) }];
    h.click("bar:Output");
    h.frame(vec![]);
    h.time += 1.0;
    h.press("menu:Full screen on Beamer (1920 × 1080)");
    let out = std::iter::once(h.let_go()).chain((0..2).map(|_| h.frame(vec![]))).find_map(|a| a.outputs.into_iter().next());
    assert_eq!(out, Some(("output".to_string(), Out::Display(0))));
    h.bar("Deck", "Wire");
    assert_eq!(h.see(|s| s.comp.deck), 3);
    h.bar("Column", "Trigger next column");
    h.bar("Composition", "Bypass output");
    assert!(h.see(|s| s.comp.bypass));
    let layers = h.see(|s| s.comp.layers.len());
    h.click("layer:0:select");
    h.bar("Layer", "Duplicate");
    assert_eq!(h.see(|s| s.comp.layers.len()), layers + 1);
    h.click("clip:0:0:name");
    h.bar("Clip", "Copy");
    assert!(h.st.clipboard.is_some());
    h.bar("View", "Bigger clips");
    assert!((h.see(|s| s.settings.clip_scale) - 1.1).abs() < 1e-9);
    h.bar("Help", "Keys");
    assert_eq!(h.st.window, Some(menu::Win::Keys));
}

#[test]
fn a_resolume_composition_is_imported() {
    let dir = Folder::new();
    let file = std::fs::read_dir("../default").ok().and_then(|d| d.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "avc")));
    let Some(file) = file else { return println!("no .avc file here") };
    let mut h = Hands::at(&dir);
    h.st.dropped = vec![file];
    h.settle();
    assert_eq!(h.st.ask.as_ref().map(|a| a.title.as_str()), Some("Imported from Resolume"));
    h.click("ask:OK");
    h.time += 1.0;
    h.settle();
    assert!(h.st.dirty && h.st.ask.is_none());
}

#[test]
fn keys_are_learned_by_clicking_and_then_play() {
    let mut h = Hands::new();
    h.click("bar:Shortcuts");
    h.click("menu:Edit keyboard shortcuts");
    h.frame(vec![]);
    // a click picks the control and does nothing else
    h.click("layer:1:bypass");
    h.tap_key("KeyG", true);
    h.tap_key("KeyG", false);
    h.click("clip:0:1:name");
    h.tap_key("KeyH", true);
    h.tap_key("KeyH", false);
    assert!(!h.see(|s| s.comp.layers[1].bypass) && h.st.undo.is_empty());
    assert_eq!(h.learned(Kind::Key).iter().map(|b| (b.src.clone(), b.target.clone())).collect::<Vec<_>>(), [("key:KeyG".into(), "layer:1:bypass".into()), ("key:KeyH".into(), "clip:0:1".into())]);

    // the settings of a shortcut
    h.click("learn:list:0");
    h.frame(vec![]);
    h.click("learn:0:Piano");
    h.click("learn:0:Target");
    h.click("learn:0:Target=Selected Clip / Layer");
    let b = h.learned(Kind::Key)[0].clone();
    assert_eq!((b.piano, b.scope.as_deref()), (true, Some("selected")));
    h.click("learn:0:relearn");
    h.tap_key("KeyJ", true);
    assert_eq!((h.learned(Kind::Key)[0].src.as_str(), h.learned(Kind::Key)[0].piano), ("key:KeyJ", true));
    h.click("learn:0:duplicate");
    h.tap_key("KeyK", true);
    assert_eq!(h.learned(Kind::Key).iter().map(|b| b.src.as_str()).collect::<Vec<_>>(), ["key:KeyJ", "key:KeyK", "key:KeyH"]);
    h.click("learn:1:delete");
    h.click("learn:done");
    assert!(h.see(|s| s.learn.kind.is_none()) && h.st.undo.is_empty());

    // and now they play
    h.tap_key("KeyH", true);
    h.tap_key("KeyH", false);
    assert!(h.see(|s| M::playing_layer(&s.rt, 0, 0, 1)) == Some(0));
    h.click("layer:2:select");
    h.tap_key("KeyJ", true);
    assert!(h.see(|s| s.comp.layers[2].bypass));
    // let go while a window is open
    h.key(egui::Key::Comma, Modifiers::COMMAND);
    h.tap_key("KeyJ", false);
    assert!(!h.see(|s| s.comp.layers[2].bypass));
    h.tap_key("KeyJ", true);
    assert!(!h.see(|s| s.comp.layers[2].bypass), "keys don't play while a window is open");
}

#[test]
fn every_control_that_can_be_learned_is_known_by_its_name() {
    let mut h = Hands::new();
    h.see(|s| done(M::set_layer_group(&mut s.comp, &mut s.rt, 0, M::GroupChoice::New, &Default::default())));
    let mut seen = std::collections::BTreeSet::new();
    for (sel, tab) in [("comp:select", "tab:Composition"), ("layer:1:select", "tab:Layer")] {
        h.click(sel);
        h.see(|s| s.start_learning(Kind::Midi));
        for _ in 0..12 {
            h.frame(vec![]);
            let marks: Vec<_> = h.st.targets.iter().filter(|t| t.1.is_positive()).map(|t| t.0.clone()).collect();
            seen.extend(marks.iter().filter_map(|n| h.see(|s| learn::target(s, n))));
            let at = h.place(tab).center() + egui::vec2(0.0, 200.0);
            h.go(at);
            h.frame(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -120.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: h.keys }]);
            (0..8).for_each(|_| drop(h.frame(vec![])));
        }
        h.see(|s| s.stop_learning());
        h.frame(vec![]);
    }
    for t in ["comp:master", "comp:speed", "comp:beatsnap", "xf:phase", "xf:curve", "xf:a", "dash:0", "dash:7", "dir", "deck:1", "deck:select", "column:select", "column:next", "tempo:tap", "tempo:bpm", "tempo:push", "group:0:column:2", "group:0:master", "layer:1:autosize", "layer:1:autopilot", "layer:1:clipselect", "clip:2:3"] {
        assert!(seen.contains(t), "{t} can't be learned: {seen:?}");
    }
}

#[test]
fn shortcut_presets_are_files() {
    let dir = Folder::new();
    dir.file("Preferences/Shortcuts/MIDI/Tour.json", r#"[{"src":"midi:n:0:1","target":"clip:0:0"}]"#);
    let mut h = Hands::at(&dir);
    assert!(h.learned(Kind::Key).len() > 30, "Arena's keys are there from the start");
    h.bar("Shortcuts", "Edit MIDI shortcuts");
    h.click("learn:presets");
    h.click("menu:Tour");
    h.settle();
    assert_eq!(h.learned(Kind::Midi)[0].target, "clip:0:0");
    h.click("learn:presets");
    h.click("menu:APC mini mk2 (built in)");
    h.settle();
    assert_eq!(h.learned(Kind::Midi).len(), 90);
    h.click("learn:presets");
    h.click("menu:Save as…");
    h.key(egui::Key::A, Modifiers::COMMAND);
    h.frame(vec![Event::Text("Mine".into())]);
    h.key(egui::Key::Enter, Modifiers::NONE);
    h.settle();
    assert_eq!(h.st.presets, ["Mine", "Tour"]);
    assert!(dir.0.join("Preferences/Shortcuts/MIDI/Mine.json").is_file());
    assert!(h.learned(Kind::Midi).len() == 90 && h.see(|s| s.learn.kind.is_some()));
}

// ---------- Advanced Output ----------
use crate::rules::output::{Pt, Screen, Slice};

impl Hands {
    fn advanced() -> Self {
        let mut h = Hands::new();
        h.key(Key::A, Modifiers::COMMAND | Modifiers::SHIFT);
        (0..3).for_each(|_| drop(h.frame(vec![])));
        h
    }

    fn screen(&self) -> Screen {
        self.see(|s| s.screens[0].clone())
    }

    fn slice(&self, k: usize) -> Slice {
        self.screen().slices[k].clone()
    }

    /// Drag something in the picture by so many points of the window.
    fn pull(&mut self, name: &str, x: f32, y: f32) {
        self.time += 1.0;
        self.press(name);
        let a = self.at;
        (1..=4).for_each(|i| self.go(a + egui::vec2(x, y) * (i as f32 / 4.0)));
        self.let_go();
        self.frame(vec![]);
    }

    /// Pixels of the picture to one point of the window.
    fn scale(&self) -> f64 {
        let (a, b) = (self.st.targets["adv:corner:0"].center(), self.st.targets["adv:corner:1"].center());
        let sl = self.slice(self.st_slice());
        (sl.corners[1][0] - sl.corners[0][0]) / f64::from(b.x - a.x)
    }

    fn st_slice(&self) -> usize {
        self.st.targets.keys().filter_map(|k| k.strip_prefix("adv:slice:")?.parse().ok()).max().unwrap()
    }
}

fn near(a: Pt, b: Pt) -> bool {
    (a[0] - b[0]).abs() < 0.5 && (a[1] - b[1]).abs() < 0.5
}

#[test]
fn slices_are_made_dragged_and_undone() {
    let mut h = Hands::advanced();
    h.click("adv:+ Slice");
    let (k, was) = (h.scale(), h.slice(1));
    h.pull("adv:corner:2", 40.0, -20.0);
    let now = h.slice(1).corners;
    assert!(near(now[2], [was.corners[2][0] + 40.0 * k, was.corners[2][1] - 20.0 * k]) && now[..2] == was.corners[..2], "{now:?}");
    h.key(Key::ArrowRight, Modifiers::SHIFT);
    h.key(Key::ArrowUp, Modifiers::NONE);
    assert!(near(h.slice(1).corners[0], [was.corners[0][0] + 10.0, was.corners[0][1] - 1.0]));
    // each of these is one step; the show has none of them
    for _ in 0..3 {
        h.key(Key::Z, Modifiers::COMMAND);
    }
    assert_eq!((h.slice(1), h.st.undo.len()), (was.clone(), 0));
    h.key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    assert_eq!(h.slice(1).corners, now);

    // what it shows of the composition: a corner makes it smaller, inside moves it
    h.click("adv:Input Selection");
    h.frame(vec![]);
    h.pull("adv:corner:0", 30.0, 30.0);
    let [x, y, w, d] = h.slice(1).input;
    assert!(x > was.input[0] && y > was.input[1] && near([x + w, y + d], [was.input[0] + was.input[2], was.input[1] + was.input[3]]));
    let c = h.place("adv:corner:0").center() + egui::vec2(60.0, 40.0);
    h.time += 1.0;
    h.go(c);
    h.button(PointerButton::Primary, true);
    h.go(c + egui::vec2(-25.0, 0.0));
    h.let_go();
    let i = h.slice(1).input;
    assert!(i[0] < x && near([i[1], i[2]], [y, w]));

    h.click("adv:slice:1:copy");
    h.click("adv:slice:0:on");
    h.click("adv:slice:2:delete");
    assert_eq!(h.screen().slices.iter().map(|s| (s.name.clone(), s.enabled)).collect::<Vec<_>>(), [("Slice 1".into(), false), ("Slice 2".into(), true)]);
    h.click("adv:slice:1");
    h.key(Key::D, Modifiers::COMMAND);
    h.key(Key::Backspace, Modifiers::NONE);
    assert_eq!(h.screen().slices.len(), 2);
    assert!(h.name_at(0, 0).is_some(), "the clips are left alone");
}

#[test]
fn polygons_masks_and_warping() {
    let mut h = Hands::advanced();
    h.hit("adv:Input Selection:Shape=Polygon");
    h.click("adv:Input Selection");
    (0..2).for_each(|_| drop(h.frame(vec![])));
    h.pull("adv:point:0", 0.0, 30.0);
    assert!(h.slice(0).poly.unwrap()[0][1] > 0.06);
    // double click between two points adds one, right click takes one away
    let middle = h.place("adv:point:0").center() + (h.place("adv:point:1").center() - h.place("adv:point:0").center()) * 0.5;
    h.time += 1.0;
    h.go(middle);
    for _ in 0..2 {
        h.button(PointerButton::Primary, true);
        h.button(PointerButton::Primary, false);
    }
    h.frame(vec![]);
    assert_eq!(h.slice(0).poly.unwrap().len(), 6);
    h.menu("adv:point:1", &[]);
    assert_eq!(h.slice(0).poly.unwrap().len(), 5);

    h.click("adv:+ Mask");
    h.frame(vec![]);
    let was = h.screen().masks[0].points.clone();
    h.pull("adv:point:2", 25.0, 25.0);
    let m = h.screen().masks[0].points.clone();
    assert!(m[2][0] > was[2][0] && m[0] == was[0]);
    h.hit("adv:Mask:Invert");
    h.click("adv:mask:0:on");
    assert!(h.screen().masks[0].invert && !h.screen().masks[0].enabled);
    h.click("adv:mask:0:delete");

    h.click("adv:slice:0");
    h.hit("adv:Output Transformation:Warping=Bezier");
    h.hit("adv:Output Transformation:Columns=+");
    let w = h.slice(0).warp.unwrap();
    assert_eq!((w.cols, w.rows, w.points.len()), (3, 2, 12));
    h.pull("adv:point:5", 20.0, 10.0);
    let n = h.slice(0).warp.unwrap();
    assert!(n.points[5][0] > w.points[5][0] && n.points.iter().zip(&w.points).filter(|(a, b)| a != b).count() == 1);
    h.hit("adv:Output Transformation:Warping=Perspective");
    assert!(h.slice(0).warp.is_none());
}

#[test]
fn every_number_of_a_screen_sets_what_it_shows() {
    let mut h = Hands::advanced();
    let all = numbers(&mut h, "adv:");
    has(&all, &[("0.opacity", "adv:Adjustments:Opacity"), ("0.brightness", "adv:Adjustments:Brightness"), ("0.blue", "adv:Adjustments:Blue"), ("0.slices.0.brightness", "adv:Output Transformation:Brightness"), ("0.slices.0.rotation", "adv:Input Selection:Rotate"), ("0.slices.0.soft.left", "adv:Edge Blending:Left"), ("0.slices.0.soft.black", "adv:Edge Blending:Black Level")]);
    assert_eq!(all.len(), 6 + 2 + 8);
    for (name, path) in [("adv:Screen:Size=height", "/0/height"), ("adv:Input Selection:Left / Top=Top", "/0/slices/0/input/1"), ("adv:Input Selection:Width / Height=Width", "/0/slices/0/input/2"), ("adv:Output Transformation:Bottom left=X", "/0/slices/0/corners/3/0")] {
        h.type_in(name, "321");
        assert_eq!(h.json().pointer(path).and_then(serde_json::Value::as_f64), Some(321.0), "{name}");
    }
}

#[test]
fn several_slices_are_lined_up() {
    let mut h = Hands::advanced();
    h.click("adv:+ Slice");
    h.keys = Modifiers::SHIFT;
    h.click("adv:slice:0");
    h.keys = Modifiers::NONE;
    h.frame(vec![]);
    h.see(|s| s.screens[0].slices[1].soft.left = 0.2);
    // the second one was picked first
    h.hit("adv:Several:Align=Left");
    h.hit("adv:Several:Match=Soft edge");
    let s = h.screen().slices;
    assert_eq!((s[0].corners[0][0], s[0].corners[0][1], s[0].soft.left), (s[1].corners[0][0], 0.0, 0.2));
    let at = h.place("adv:canvas").center();
    h.go(at);
    h.button(PointerButton::Secondary, true);
    h.button(PointerButton::Secondary, false);
    h.frame(vec![]);
    h.click("menu:Left half");
    let (w, d) = (h.screen().width, h.screen().height);
    assert_eq!(h.slice(1).corners, [[0.0, 0.0], [w / 2.0, 0.0], [w / 2.0, d], [0.0, d]]);
}

#[test]
fn screens_go_to_displays_and_their_windows_close_with_them() {
    let mut h = Hands::advanced();
    h.st.displays = vec![Display { name: "Desk".into(), size: (2560, 1440) }, Display { name: "Projector".into(), size: (1920, 1080) }];
    h.click("adv:+ Screen");
    h.click("menu:Screen (a display or a window)");
    h.click("adv:Send to display");
    h.press("send:1:Full screen on Projector (1920 × 1080)");
    let id = h.see(|s| s.screens[1].id.clone());
    let asked = std::iter::once(h.let_go()).chain((0..2).map(|_| h.frame(vec![]))).find(|a| !a.outputs.is_empty()).unwrap();
    assert_eq!(asked.outputs, [(format!("screen:{id}"), Out::Display(1))]);
    assert_eq!(h.see(|s| s.screens[1].display.clone()).as_deref(), Some("Projector"));
    h.st.open.insert(format!("screen:{id}"));
    h.press("adv:screen:1:delete");
    let asked = std::iter::once(h.let_go()).chain((0..2).map(|_| h.frame(vec![]))).find(|a| !a.outputs.is_empty()).unwrap();
    assert_eq!(asked.outputs[0], (format!("screen:{id}"), Out::Closed));
}

#[test]
fn lights_are_placed_and_their_kinds_edited() {
    let mut h = Hands::advanced();
    h.click("adv:+ Screen");
    h.click("menu:Lumiverse (DMX lights)");
    h.see(|s| s.screens.swap(0, 1));
    h.click("adv:screen:0");
    for kind in ["LED Bar 8", "RGB Par"] {
        h.hit("adv:Lumiverse:Add");
        h.click(&format!("adv:Lumiverse:Add={kind}"));
        h.frame(vec![]);
    }
    let f = h.screen().fixtures;
    assert_eq!((f[0].address, f[1].address), (1, 25), "after the 24 channels of the bar");
    h.pull("adv:resize:0", 30.0, 20.0);
    let g = h.screen().fixtures;
    assert!(g[1].w > f[1].w && g[1].x == f[1].x && g[0] == f[0]);
    h.type_in("adv:Light:Start channel=Channel", "100");
    h.hit("adv:Lumiverse:DMX output=on");
    assert!(h.screen().fixtures[1].address == 100 && h.see(|s| s.settings.dmx.output));
    let steps = h.st.adv.undo_steps();
    h.choose("adv:Kinds of light:Colours", "GRB");
    assert_eq!((h.see(|s| s.settings.fixture_types[0].color_space.clone()).as_str(), h.st.adv.undo_steps()), ("GRB", steps));
    h.hit("adv:Kinds of light:New");
    h.type_in("adv:Kinds of light:Pixels=Columns", "12");
    assert_eq!(h.see(|s| s.settings.fixture_types.last().unwrap().pixels_x), 12);
}

#[test]
fn the_setup_is_kept_apart_from_the_show() {
    let dir = Folder::new();
    dir.file("Preferences/advanced_output.json", r#"[{"id":"a","name":"Wall","width":800,"height":600,"slices":[{"name":"One"}],"resolumeDisplay":"X"}]"#);
    dir.file("Preferences/AdvancedOutput/Club.json", r#"[{"name":"Left"},{"name":"Right"}]"#);
    let mut h = Hands::at(&dir);
    assert_eq!((h.screen().name.as_str(), h.slice(0).corners[2]), ("Wall", [800.0, 600.0]));
    let mine = dir.0.join("Preferences/advanced_output.json");
    h.bar("Output", "Advanced…");
    h.click("adv:slice:0:copy");
    (0..20).for_each(|_| drop(h.frame(vec![])));
    h.settle();
    let kept: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&mine).unwrap()).unwrap();
    assert_eq!((kept[0]["slices"].as_array().unwrap().len(), kept[0]["resolumeDisplay"].as_str()), (2, Some("X")));
    h.click("adv:Presets");
    h.click("menu:Club");
    h.settle();
    assert_eq!(h.see(|s| s.screens.iter().map(|x| x.name.clone()).collect::<Vec<_>>()), ["Left", "Right"]);
    h.click("adv:Undo");
    assert_eq!(h.screen().slices.len(), 2);
}

#[test]
fn sound_and_picture_can_be_taken_off_a_clip() {
    let mut h = Hands::new();
    h.see(|s| s.comp.decks[0].clips[0][0].as_mut().unwrap().source = crate::rules::types::Source::new(serde_json::json!({ "type": "video", "path": "/a.mov" })));
    let clip = |h: &Hands| h.see(|s| s.comp.decks[0].clips[0][0].clone());
    h.menu("clip:0:0:name", &["Strip Audio"]);
    assert!(clip(&h).unwrap().audio.muted);
    h.key(Key::Z, Modifiers::COMMAND);
    h.menu("clip:0:0:name", &["Strip Video"]);
    let c = clip(&h).unwrap();
    assert!(c.source.is(&["audio"]) && c.source.str("path") == "/a.mov");
    h.key(Key::Z, Modifiers::COMMAND);
    h.menu("clip:0:0:name", &["Strip Audio"]);
    h.menu("clip:0:0:name", &["Strip Video"]);
    assert!(clip(&h).is_none(), "nothing is left of it");
}

#[test]
fn text_clips_come_from_the_menu_of_an_empty_slot() {
    let mut h = Hands::new();
    h.see(|s| s.comp.decks[0].clips[0][7] = None);
    for (name, kind) in [("Text Block", "block"), ("Text Animator", "animator")] {
        h.menu("clip:0:7", &[name]);
        let c = h.see(|s| s.comp.decks[0].clips[0][7].clone()).unwrap();
        assert_eq!((c.source.str("type"), c.source.str("kind"), &*c.name), ("text", kind, name));
        h.key(Key::Z, Modifiers::COMMAND);
        assert!(h.see(|s| s.comp.decks[0].clips[0][7].is_none()));
    }
}

#[test]
fn recording_and_snapshots_are_asked_for_and_their_files_become_clips() {
    use crate::record::{News, Order, State as R, What};
    let dir = Folder::new();
    let mut h = Hands::at(&dir);
    let orders = |h: &Hands| std::mem::take(&mut *h.shared.record.orders.lock().unwrap());
    let tell = |h: &mut Hands, what, file| {
        h.shared.record.news.lock().unwrap().push(News { what, file });
        h.frame(vec![]);
    };

    // the button in the title bar, with what is chosen in the Record list
    h.click("browser:Record");
    h.choose("record:Recording:Source", "Preview");
    h.choose("record:Recording:Preset", "H264 High Quality");
    h.click("record");
    let list = orders(&h);
    let [Order::Start(m)] = &list[..] else { panic!("not started") };
    assert_eq!((m.preview, m.bits, m.sound), (true, 24_000_000, true));
    assert!(m.path.starts_with(h.st.store.dir.as_ref().unwrap().join("Recorded")) && m.path.extension().unwrap() == "mp4", "{:?}", m.path);
    assert!(!h.see(|s| s.settings.record_quality.is_empty()));

    // the key stops it; while it is being saved nothing new begins
    *h.shared.record.state.lock().unwrap() = R::On(std::time::Instant::now());
    h.key(Key::R, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(matches!(orders(&h)[..], [Order::Stop]));
    *h.shared.record.state.lock().unwrap() = R::Saving;
    h.click("record:big");
    h.frame(vec![]);
    assert!(orders(&h).is_empty());
    *h.shared.record.state.lock().unwrap() = R::Off;

    // the movie goes into the first empty slot of the selected layer; undo takes it out again
    h.see(|s| s.select(Selection::Layer(1)));
    let free = h.see(|s| (0..).find(|c| M::clip_at(&s.comp, s.comp.deck, 1, *c).is_none()).unwrap());
    tell(&mut h, What::Movie, Ok("/r/Show 1.mp4".into()));
    assert_eq!(h.name_at(1, free).as_deref(), Some("Show 1"));
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.name_at(1, free), None);
    h.see(|s| s.settings.after_recording = K::AFTER_RECORDING[0].into());
    tell(&mut h, What::Movie, Ok("/r/Show 2.mp4".into()));
    assert_eq!(h.name_at(1, free), None);

    // snapshots
    h.bar("Output", "Snapshot");
    assert!(matches!(&orders(&h)[..], [Order::Shot(None, p)] if p.to_string_lossy().contains("output")));
    h.menu("clip:0:0", &["Snapshot"]);
    assert!(matches!(&orders(&h)[..], [Order::Shot(Some((0, 0)), _)]));
    let free = h.see(|s| (0..).find(|c| M::clip_at(&s.comp, s.comp.deck, 0, *c).is_none()).unwrap());
    tell(&mut h, What::Clip, Ok("/r/Plasma.png".into()));
    assert_eq!(h.name_at(0, free).as_deref(), Some("Plasma"));
    tell(&mut h, What::Output, Err("the disk is full".into()));
    assert!(h.st.told.2 && h.st.told.0.contains("the disk is full"));
}

#[test]
fn the_output_menu_sets_the_marks_and_closes_all_windows() {
    let mut h = Hands::new();
    for name in ["Show FPS", "Show Display Info", "Show Test Card"] {
        h.bar("Output", name);
    }
    h.see(|s| assert!(s.settings.output.fps && s.settings.output.info && s.settings.output.test_card));
    let screen = h.see(|s| format!("screen:{}", s.screens[0].id));
    h.st.open = ["output".to_string(), screen.clone()].into();
    h.click("bar:Output");
    h.frame(vec![]);
    let p = h.place("menu:Close all output windows").center();
    h.go(p);
    h.button(PointerButton::Primary, true);
    let closed: Vec<_> = std::iter::once(h.let_go()).chain((0..2).map(|_| h.frame(vec![]))).flat_map(|a| a.outputs).collect();
    assert_eq!(closed, [("output".to_string(), Out::Closed), (screen, Out::Closed)]);
}

#[test]
fn the_transport_of_a_layer_is_beside_its_faders() {
    let mut h = Hands::new();
    h.see(|s| s.trigger_cell(0, 0));
    h.frame(vec![]);
    assert!(!h.st.targets.contains_key("layer:0:pause"));
    h.bar("View", "Show layer transport controls");
    assert!(h.see(|s| s.settings.show_layer_transport) && !h.st.targets.contains_key("layer:1:pause"), "nothing plays in layer 2");
    let clip = |h: &Hands| h.see(|s| { let c = s.comp.decks[0].clips[0][0].as_ref().unwrap(); (c.direction, c.play_mode.clone(), s.rt.layers[0].playing.as_ref().unwrap().dir) });
    h.click("layer:0:backward");
    assert_eq!((clip(&h).0, clip(&h).2), (-1, -1));
    // paused, it still knows which way it went
    h.click("layer:0:pause");
    assert_eq!((clip(&h).0, clip(&h).2), (0, -1));
    h.click("layer:0:forward");
    assert_eq!((clip(&h).0, clip(&h).2), (1, 1));
    let modes: Vec<String> = (0..5).map(|_| { h.click("layer:0:mode"); clip(&h).1 }).collect();
    assert_eq!(modes, ["Bounce", "Random", "Play Once & Clear", "Play Once & Hold", "Loop"]);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(clip(&h).1, "Play Once & Hold");
    // however small the clips are, nothing covers anything else or leaves its layer
    for transport in [true, false] {
        for scale in [0.6, 0.7, 0.8, 0.9, 1.0, 1.3, 2.0] {
            h.see(|s| (s.settings.clip_scale, s.settings.show_layer_transport) = (scale, transport));
            h.frame(vec![]);
            h.frame(vec![]);
            let at = |n: &str| h.st.targets.get(&format!("layer:0:{n}"));
            let column: Vec<Rect> = ["pause", "scrub", "transition", "prev"].iter().filter_map(|n| at(n).copied()).collect();
            assert!(column.len() >= 3 && at("pause").is_some() == transport, "{} at {scale}", column.len());
            let all = at("clear").unwrap();
            assert!(column[0].top() >= all.top() - 0.1 && column.last().unwrap().bottom() <= all.bottom() + 0.1, "outside at {scale}");
            assert!(column.windows(2).all(|p| p[0].bottom() < p[1].top() + 0.1) && column.iter().all(|r| r.height() >= 11.0), "{column:?} at {scale}");
        }
    }
}

#[test]
fn a_clip_gets_its_thumbnail_from_a_file() {
    let dir = Folder::new();
    let file = dir.file("m/cover.png", "");
    let mut h = Hands::at(&dir);
    let thumb = |h: &Hands| h.see(|s| s.comp.decks[0].clips[0][0].as_ref().unwrap().thumb.clone());
    h.st.choose = vec![file.clone().into()];
    h.menu("clip:0:0:name", &["Thumbnail", "Load from file…"]);
    h.settle();
    assert_eq!(thumb(&h), Some(serde_json::json!({ "file": file })));
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(thumb(&h), None);
    h.key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    h.menu("clip:0:0:name", &["Thumbnail", "Revert to original"]);
    assert_eq!(thumb(&h), None);
}

#[test]
fn a_report_says_what_is_going_on() {
    let dir = Folder::new();
    let mut h = Hands::at(&dir);
    h.see(|s| s.trigger_cell(1, 2));
    h.bar("Help", "Save diagnostic report");
    assert!(h.st.told.0.starts_with("Report saved: "), "{:?}", h.st.told);
    let path = h.st.told.0.trim_start_matches("Report saved: ");
    assert!(path.contains("Debug"));
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!((v["version"].as_str(), v["layers"][1]["playing"]["column"].as_u64()), (Some(env!("CARGO_PKG_VERSION")), Some(3)));
    let name = h.see(|s| s.comp.decks[0].clips[1][2].as_ref().unwrap().name.clone());
    assert_eq!(v["layers"][1]["playing"]["clip"]["clip"]["name"], name.as_str());
    assert!(v["layers"][0]["playing"].is_null() && v["composition"]["decks"].is_null() && v["composition"]["bitDepth"] == 8 && !v["screens"].as_array().unwrap().is_empty());
}

#[test]
fn a_clip_gets_a_time_to_start() {
    let mut h = Hands::new();
    let times = |h: &Hands| h.see(|s| (0..3).map(|l| s.comp.decks[0].clips[l][1].as_ref().unwrap().start_at.clone()).collect::<Vec<_>>());
    let far = Some("2999-12-31 23:59:00".to_string());
    // the whole column from its menu
    h.menu("column:1", &["Start column at a set time…"]);
    h.frame(vec![]);
    // the day is chosen with buttons, the time is typed
    let today = crate::rules::schedule::now().date();
    h.click("start:Tomorrow");
    h.click("start:day after");
    assert_eq!(h.st.start.as_ref().unwrap().day, today + chrono::Days::new(2));
    h.click("start:day before");
    h.click("start:Today");
    assert_eq!(h.st.start.as_ref().unwrap().day, today);
    h.st.start.as_mut().unwrap().day = chrono::NaiveDate::from_ymd_opt(2999, 12, 31).unwrap();
    h.st.start.as_mut().unwrap().time = "23:59".into();
    h.key(Key::Enter, Modifiers::NONE);
    h.frame(vec![]);
    assert_eq!(times(&h), vec![far.clone(); 3]);
    // the time that comes first is at the top, and leads to its clip
    h.see(|s| s.comp.deck = 1);
    h.frame(vec![]);
    h.click("next start");
    h.frame(vec![]);
    assert!(h.see(|s| s.comp.deck == 0 && s.sel == Selection::Clip(0, 1)));
    // one clip in its properties
    h.hit("clip:Triggering:+1 day");
    assert_eq!(times(&h), [Some("3000-01-01 23:59:00".into()), far.clone(), far.clone()]);
    h.hit("clip:Triggering:Off");
    assert_eq!(times(&h), [None, far.clone(), far.clone()]);
    // what isn't a time, or has passed, can't be set
    h.hit("clip:Triggering:Start at");
    for (day, time) in [(today, "11:59 pm"), (today - chrono::Days::new(1), "23:59:00")] {
        let c = h.st.start.as_mut().unwrap();
        (c.day, c.time) = (day, time.into());
        h.key(Key::Enter, Modifiers::NONE);
        h.click("start:Set");
        assert!(h.st.start.is_some() && times(&h)[0].is_none());
    }
    h.click("start:Cancel");
    assert!(h.st.start.is_none());
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(times(&h)[0].as_deref(), Some("3000-01-01 23:59:00"), "it can be undone");
}

#[test]
fn a_window_of_another_app_becomes_a_clip() {
    let mut h = Hands::new();
    h.st.windows = Some(Ok(vec!["Browser – Countdown".into()]));
    h.st.cameras = Some(vec![]);
    h.click("browser:Sources");
    h.frame(vec![]);
    h.click("clip:0:7");
    h.reveal("browser:Browser – Countdown");
    h.twice("browser:Browser – Countdown");
    let clip = h.see(|s| s.comp.decks[0].clips.iter().flatten().flatten().find(|c| c.source.is(&["camera"])).cloned()).expect("it is loaded");
    assert_eq!((clip.name.as_str(), clip.source.str("label")), ("Browser – Countdown", "Window: Browser – Countdown"));
}

#[test]
fn a_pasted_link_becomes_a_clip() {
    let mut h = Hands::new();
    h.st.cameras = Some(vec![]);
    h.click("browser:Sources");
    h.frame(vec![]);
    let mut add = |text: &str| {
        h.click("clip:0:0:name");
        h.reveal("browser:link");
        h.click("browser:link");
        h.frame(vec![]);
        h.st.paste = true;
        h.frame(vec![Event::Paste(text.into())]);
        h.key(Key::Enter, Modifiers::NONE);
        h.frame(vec![]);
        let clip = h.see(|s| s.comp.decks[0].clips[0][0].clone().unwrap());
        (clip.name.clone(), clip.source.str("label").to_string(), h.st.ask.is_some())
    };
    assert_eq!(add("https://youtu.be/aqz-KE-bpKQ?si=x"), ("YouTube".into(), "Link: https://www.youtube.com/watch?v=aqz-KE-bpKQ".into(), false));
    assert_eq!(add("nothing"), ("YouTube".into(), "Link: https://www.youtube.com/watch?v=aqz-KE-bpKQ".into(), true));
    // the sound of a link is switched for all its clips
    h.click("ask:OK");
    h.see(|s| {
        let clip = s.comp.decks[0].clips[0][0].clone();
        s.comp.decks[0].clips[1][0] = clip.map(|c| Clip { id: "other".into(), ..c });
    });
    h.click("clip:0:0:name");
    h.frame(vec![]);
    for silent in [true, false] {
        h.hit("clip:Source:Sound");
        h.see(|s| (0..2).for_each(|l| assert_eq!(s.comp.decks[0].clips[l][0].as_ref().unwrap().source.0["muted"], silent)));
    }
}
