use super::*;
use serde_json::json;

fn setup(kind: Kind, bindings: Vec<Binding>) -> Session {
    let mut s = Session::new(Comp::default());
    s.sel = Selection::Clip(1, 2);
    *s.settings.shortcuts.of_mut(kind) = bindings;
    s
}
/// A binding with options, written as in a settings file.
fn b(v: Value) -> Binding {
    serde_json::from_value(v).unwrap()
}
fn cc(s: &mut Session, n: u8, v: u8) {
    s.on_midi(&[0xb0, n, v], 0.0);
}
fn note(s: &mut Session, n: u8, v: u8) {
    s.on_midi(&[if v > 0 { 0x90 } else { 0x80 }, n, v], 0.0);
}
fn key(s: &mut Session, code: &str, down: bool) {
    let (shift, code) = code.strip_prefix("Shift+").map_or((false, code), |c| (true, c));
    s.on_key(KeyPress { code, shift, ..KeyPress::default() }, down, 0.0);
}
fn tap(s: &mut Session, code: &str) {
    key(s, code, true);
    key(s, code, false);
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} != {b}");
}
fn opacity(s: &Session, l: usize) -> f64 {
    s.comp.layers[l].opacity
}
fn cols(s: &Session) -> Vec<Option<usize>> {
    s.rt.layers.iter().map(|l| l.playing.as_ref().map(|p| p.col)).collect()
}

#[test]
fn old_source_to_target_maps_become_binding_lists() {
    let s: Bindings = serde_json::from_value(json!({ "midi": { "midi:n:0:1": "clip:0:0" } })).unwrap();
    assert_eq!(s.midi, [Binding::new("midi:n:0:1", "clip:0:0")]);
    assert_eq!(apc_mini_mk2().len(), 8 * 8 + 8 * 3 + 2);
}

#[test]
fn cc_absolute_with_range_and_invert() {
    let mut s = setup(Kind::Midi, vec![
        b(json!({ "src": "midi:c:0:1", "target": "layer:0:opacity", "min": 0.2, "max": 0.6 })),
        b(json!({ "src": "midi:c:0:2", "target": "layer:1:opacity", "invert": true })),
    ]);
    cc(&mut s, 1, 127);
    near(opacity(&s, 0), 0.6);
    cc(&mut s, 1, 0);
    near(opacity(&s, 0), 0.2);
    cc(&mut s, 2, 127);
    assert_eq!(opacity(&s, 1), 0.0);
}

#[test]
fn cc_relative_and_fake_relative_step_the_value() {
    let mut s = setup(Kind::Midi, vec![
        b(json!({ "src": "midi:c:0:1", "target": "layer:0:opacity", "mode": "Relative", "steps": 10 })),
        b(json!({ "src": "midi:c:0:2", "target": "layer:1:opacity", "mode": "Fake Relative", "steps": 10 })),
    ]);
    s.comp.layers[0].opacity = 0.5;
    cc(&mut s, 1, 1);
    cc(&mut s, 1, 1);
    near(opacity(&s, 0), 0.7);
    cc(&mut s, 1, 127); // -1
    near(opacity(&s, 0), 0.6);
    s.comp.layers[1].opacity = 0.5;
    cc(&mut s, 2, 60);
    cc(&mut s, 2, 62);
    near(opacity(&s, 1), 0.7);
    cc(&mut s, 2, 127);
    cc(&mut s, 2, 127); // at the end stop it keeps counting up
    assert_eq!(opacity(&s, 1), 1.0);
}

#[test]
fn a_cc_on_a_button_acts_once_per_crossing_and_button_mode_on_a_slider_toggles() {
    let mut s = setup(Kind::Midi, vec![
        b(json!({ "src": "midi:c:0:1", "target": "clip:0:0" })),
        b(json!({ "src": "midi:c:0:2", "target": "layer:0:opacity", "mode": "Button", "min": 0, "max": 0.1 })),
    ]);
    let pos = |s: &Session| s.rt.layers[0].playing.as_ref().unwrap().pos;
    cc(&mut s, 1, 100);
    M::update(&mut s.comp, &mut s.rt, 1.0, 10.0, &|_| None);
    cc(&mut s, 1, 110);
    assert!(pos(&s) > 0.09, "not retriggered while it stays above the middle");
    cc(&mut s, 1, 10);
    cc(&mut s, 1, 100);
    assert!(pos(&s) < 0.01, "retriggered after coming back up");
    cc(&mut s, 2, 127);
    assert_eq!(opacity(&s, 0), 0.0);
    cc(&mut s, 2, 0);
    cc(&mut s, 2, 127);
    near(opacity(&s, 0), 0.1);
}

#[test]
fn buttons_on_sliders_toggle_piano_invert_value_velocity() {
    let mut s = setup(Kind::Key, vec![
        b(json!({ "src": "key:A", "target": "layer:0:opacity", "min": 0, "max": 0.1 })),
        b(json!({ "src": "key:B", "target": "layer:1:opacity", "min": 0, "max": 0.1, "piano": true })),
        b(json!({ "src": "key:C", "target": "layer:2:opacity", "piano": true, "invert": true })),
        b(json!({ "src": "key:D", "target": "comp:master", "mode": "Value", "max": 0.3 })),
    ]);
    tap(&mut s, "A");
    assert_eq!(opacity(&s, 0), 0.0);
    key(&mut s, "A", true);
    near(opacity(&s, 0), 0.1);
    key(&mut s, "B", true);
    near(opacity(&s, 1), 0.1);
    key(&mut s, "B", false);
    assert_eq!(opacity(&s, 1), 0.0);
    key(&mut s, "C", true);
    assert_eq!(opacity(&s, 2), 0.0);
    key(&mut s, "C", false);
    assert_eq!(opacity(&s, 2), 1.0);
    key(&mut s, "D", true);
    near(s.comp.master, 0.3);
    let mut m = setup(Kind::Midi, vec![b(json!({ "src": "midi:n:0:5", "target": "layer:0:opacity", "mode": "Velocity", "min": 0.5, "max": 1 }))]);
    note(&mut m, 5, 127);
    assert_eq!(opacity(&m, 0), 1.0);
    note(&mut m, 5, 0);
    assert_eq!(opacity(&m, 0), 0.5);
}

#[test]
fn toggle_buttons_toggle_and_piano_holds() {
    let mut s = setup(Kind::Key, vec![Binding::new("key:A", "comp:bypass"), Binding { piano: true, ..Binding::new("key:B", "layer:0:solo") }]);
    tap(&mut s, "A");
    assert!(s.comp.bypass);
    key(&mut s, "A", true);
    assert!(!s.comp.bypass);
    key(&mut s, "B", true);
    assert!(s.comp.layers[0].solo);
    key(&mut s, "B", false);
    assert!(!s.comp.layers[0].solo);
}

#[test]
fn shortcut_target_selected_and_this() {
    let mut s = setup(Kind::Key, vec![
        b(json!({ "src": "key:A", "target": "layer:0:opacity", "scope": "selected", "mode": "Value", "max": 0.4 })),
        b(json!({ "src": "key:B", "target": "clip:0:3", "scope": "this", "ref": null })),
    ]);
    let id = s.follow("clip:0:3");
    s.settings.shortcuts.key[1].follows.clone_from(&id);
    key(&mut s, "A", true);
    near(opacity(&s, 1), 0.4); // acted on the selected layer
    M::add_column(&mut s.comp, &mut s.rt, 0); // the clip moves one column to the right
    M::move_layer(&mut s.comp, &mut s.rt, 0, 2); // and its layer to the top
    tap(&mut s, "B");
    assert_eq!(s.rt.layers[2].playing.as_ref().map(|p| p.clip_id.clone()), id);
    M::remove_layer(&mut s.comp, &mut s.rt, 2);
    tap(&mut s, "B"); // gone: nothing happens
    assert_eq!(cols(&s), [None, None]);
}

#[test]
fn shortcut_groups_next_direct_items_cycling_piano_and_cc_through_the_list() {
    let mut s = setup(Kind::Key, vec![
        Binding::new("key:N", "layer:0:blend"),
        b(json!({ "src": "key:C", "target": "layer:1:blend", "item": "Multiply" })),
        b(json!({ "src": "key:C", "target": "layer:1:blend", "item": "Screen" })),
        b(json!({ "src": "key:P", "target": "layer:2:blend", "item": "Darken", "piano": true })),
    ]);
    key(&mut s, "N", true);
    assert_eq!(s.comp.layers[0].blend, "50 Add");
    for want in ["Multiply", "Screen", "Multiply"] {
        tap(&mut s, "C");
        assert_eq!(s.comp.layers[1].blend, want);
    }
    key(&mut s, "P", true);
    assert_eq!(s.comp.layers[2].blend, "Darken");
    key(&mut s, "P", false);
    assert_eq!(s.comp.layers[2].blend, "Add");
    s.settings.shortcuts.midi = vec![Binding::new("midi:c:0:9", "layer:0:clipselect")];
    cc(&mut s, 9, 127);
    assert_eq!(cols(&s)[0], Some(4), "the top of the knob is the last clip of the layer");
    cc(&mut s, 9, 0);
    assert_eq!(cols(&s)[0], Some(0));
}

#[test]
fn pad_lights_follow_clip_and_toggle_state() {
    let mut s = setup(Kind::Midi, apc_mini_mk2());
    s.sel = Selection::Comp;
    assert!(s.pad_lights().contains(&[0x90, 0, 32]), "a loaded, stopped clip is lit dimly");
    M::trigger(&s.comp, &mut s.rt, 0, 0);
    s.comp.layers[2].bypass = true;
    let lights = s.pad_lights();
    assert!(lights.contains(&[0x90, 0, 95]) && lights.contains(&[0x90, 102, 127]));
    assert!(s.pad_lights().is_empty(), "only changes are sent");
}

#[test]
fn arenas_default_keyboard_preset() {
    let mut s = setup(Kind::Key, default_keys());
    // every key is used once, except P which moves the selected clip both ways
    let srcs: Vec<String> = default_keys().into_iter().map(|b| b.src).collect();
    let twice: Vec<&String> = srcs.iter().enumerate().filter(|(i, s)| srcs[..*i].contains(s)).map(|x| x.1).collect();
    assert_eq!(twice, ["key:KeyP"]);
    // Shift + number connects a column; Shift + X disconnects everything; Shift + B bypasses the composition
    tap(&mut s, "Shift+Digit2");
    assert_eq!(cols(&s), [Some(1); 3]);
    tap(&mut s, "Shift+ArrowRight");
    assert_eq!(M::current_column(&s.comp, &s.rt), Some(2));
    tap(&mut s, "Shift+KeyX");
    assert_eq!(cols(&s), [None; 3]);
    tap(&mut s, "Shift+KeyB");
    assert!(s.comp.bypass);
    // a plain key acts on the selected layer: 3 selects layer 3, W fires its second clip, B / S / X act on it
    tap(&mut s, "Digit3");
    assert_eq!(s.sel, Selection::Layer(2));
    tap(&mut s, "KeyW");
    assert_eq!(cols(&s), [None, None, Some(1)]);
    tap(&mut s, "KeyB");
    tap(&mut s, "KeyS");
    assert_eq!((s.comp.layers[2].bypass, s.comp.layers[2].solo, s.comp.layers[0].bypass), (true, true, false));
    tap(&mut s, "KeyX");
    assert_eq!(cols(&s)[2], None);
    // M, A and V are faders in Mouse mode: nothing changes on the press, the mouse sets the value while held
    let before = opacity(&s, 2);
    key(&mut s, "KeyV", true);
    assert_eq!(opacity(&s, 2), before);
    s.mouse_moved(0.5, 0.75);
    near(opacity(&s, 2), 0.25);
    key(&mut s, "KeyV", false);
    s.mouse_moved(0.5, 0.0);
    near(opacity(&s, 2), 0.25); // released: the mouse no longer moves it
    // P moves the selected clip in both directions at once
    s.sel = Selection::Clip(0, 0);
    key(&mut s, "KeyP", true);
    s.mouse_moved(0.75, 0.5);
    key(&mut s, "KeyP", false);
    let t = &clip_at(&s.comp, 0, 0, 0).unwrap().transform;
    assert_eq!((t.x, t.y), (s.comp.width / 2.0, 0.0));
    // tempo keys
    let bpm = s.comp.tempo.bpm;
    tap(&mut s, "Period");
    assert_eq!(s.comp.tempo.bpm, bpm * 2.0);
    tap(&mut s, "Comma");
    assert_eq!(s.comp.tempo.bpm, bpm);
    s.rt.beat = 7.0;
    tap(&mut s, "Slash");
    assert_eq!(s.rt.beat, 0.0);
    assert_eq!(source_label("key:Shift+Digit1"), "shift + !");
    assert_eq!(source_label("key:Shift+ArrowRight"), "shift + cursor right");
}

#[test]
fn learning_adds_and_removes_shortcuts() {
    let mut s = setup(Kind::Midi, vec![]);
    s.start_learning(Kind::Midi);
    note(&mut s, 5, 127); // nothing picked yet
    s.learn_target("layer:0:opacity");
    assert_eq!(s.status, "Layer 1 opacity: Press MIDI note or dial MIDI controller.");
    note(&mut s, 5, 127);
    note(&mut s, 5, 0); // letting go adds nothing
    cc(&mut s, 7, 3);
    note(&mut s, 5, 127); // the same again changes nothing
    assert_eq!(s.settings.shortcuts.midi, [Binding::new("midi:n:0:5", "layer:0:opacity"), Binding::new("midi:c:0:7", "layer:0:opacity")]);
    assert_eq!(s.labels(&Kind::ALL)["layer:0:opacity"], "Note 5 · CC 7");
    assert_eq!(opacity(&s, 0), 1.0, "nothing is played while learning");
    tap(&mut s, "Backspace");
    assert!(s.settings.shortcuts.midi.is_empty());
    tap(&mut s, "Escape");
    assert_eq!(s.learn.kind, None);
}

#[test]
fn midi_clock_sets_the_tempo_and_stop_pauses() {
    let mut s = setup(Kind::Midi, vec![]);
    let tick = 60.0 / 140.0 / 24.0;
    let clock = |s: &mut Session| (0..60).for_each(|i| s.on_midi(&[0xf8], f64::from(i) * tick));
    clock(&mut s);
    assert_eq!(s.comp.tempo.bpm, K::EXAMPLE_TEMPO, "off until switched on in Preferences");
    s.settings.midi.clock = true;
    clock(&mut s);
    assert_eq!(s.comp.tempo.bpm, 140.0);
    s.on_midi(&[0xfc], 1.0);
    assert!(s.rt.paused);
    s.rt.beat = 3.5;
    s.on_midi(&[0xfa], 1.0);
    assert_eq!((s.rt.paused, s.rt.beat), (false, 0.0));
}

#[test]
fn piano_and_toggle_clips() {
    let mut s = setup(Kind::Midi, vec![Binding::new("midi:n:0:1", "clip:0:0")]);
    s.comp.trigger_style = "Piano".into();
    note(&mut s, 1, 127);
    assert_eq!(cols(&s)[0], Some(0));
    note(&mut s, 1, 0);
    assert_eq!(cols(&s)[0], None);
    s.comp.trigger_style = "Toggle".into();
    for want in [Some(0), None] {
        note(&mut s, 1, 127);
        note(&mut s, 1, 0);
        assert_eq!(cols(&s)[0], want);
    }
}
