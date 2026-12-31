//! Shortcuts: keys on their way to the show, and editing. While editing, a click on a control picks it, and the next
//! key, MIDI control, DMX channel or OSC message plays it from then on.
use super::panels::scroll;
use super::rows::*;
use super::*;
use crate::rules::shortcuts::{apc_mini_mk2, default_keys, is_fader, is_toggle, source_label, target_label, Binding, KeyPress, BUTTON_MODES, CC_MODES, ITEMS, SCOPES};
use crate::rules::{digits, fits};
use egui::{pos2, Align2, Sense};
use serde_json::Value;

/// A key that went down or up. `code` is its place on the keyboard ("KeyA", "Digit1").
pub struct Key {
    pub code: String,
    pub down: bool,
    pub shift: bool,
    pub alt: bool,
    /// Cmd or Ctrl
    pub command: bool,
}

/// Keys and the mouse, before the window is drawn.
pub fn input(ui: &Ui, st: &mut State, s: &mut Session, now: f64) {
    let busy = st.rename.is_some() || st.start.is_some() || st.ask.is_some() || st.window.is_some() || ui.ctx().text_edit_focused();
    st.taken = false;
    for k in std::mem::take(&mut st.keys) {
        let extra = ["Shift", "Super", "Meta", "Alt", "Control", "Caps", "Fn"].iter().any(|m| k.code.starts_with(m));
        // a key that is held is always let go, whatever is open by then
        if extra || (busy && k.down) {
            continue;
        }
        let press = KeyPress { code: &k.code, shift: k.shift, alt: k.alt, command: k.command };
        st.taken |= s.on_key(press, k.down, now);
    }
    if let Some(p) = ui.input(|i| i.events.iter().rev().find_map(|e| if let egui::Event::PointerMoved(p) = e { Some(*p) } else { None })) {
        let all = ui.ctx().content_rect();
        s.mouse_moved(f64::from((p.x - all.left()) / all.width()), f64::from((p.y - all.top()) / all.height()));
    }
    // a shortcut can select too: show the properties that go with it
    if st.was.as_ref() != Some(&s.sel) {
        if st.was.is_some() && matches!(s.sel, Selection::Layer(_)) {
            st.tab = panels::Tab::Layer;
        }
        st.was = Some(s.sel.clone());
    }
}

pub fn start(s: &mut Session, st: &mut State, kind: Kind) {
    s.start_learning(kind);
    st.window = None;
    presets::look(st, folder(kind));
}

const TARGETS: &[&str] = &[
    "clip:#:#", "column:#", "column:next", "column:prev", "comp:clear", "comp:bypass", "comp:master", "comp:speed", "comp:beatsnap", "group:#:bypass", "group:#:solo", "group:#:master",
    "group:#:clear", "group:#:column:#", "layer:#:clear", "layer:#:bypass", "layer:#:solo", "layer:#:blend", "layer:#:master", "layer:#:volume", "layer:#:opacity", "layer:#:select",
    "layer:#:clipselect", "layer:#:next", "layer:#:prev", "xf:a", "xf:b", "xf:phase", "deck:#", "tempo:pause", "tempo:bpm", "tempo:pull", "tempo:push", "tempo:half", "tempo:double", "tempo:tap",
    "tempo:resync",
];

/// What a shortcut on this control does; None when it can't have one, or when none is being edited.
pub fn target(s: &Session, name: &str) -> Option<String> {
    s.learn.kind?;
    if TARGETS.iter().any(|t| fits(t, name, ':').is_some()) {
        return Some(name.into());
    }
    if fits("clip:#:#:name", name, ':').is_some() {
        return Some(name.trim_end_matches(":name").into());
    }
    Some(match name {
        "comp:select" => "column:select".into(),
        "deck:add" => "deck:select".into(),
        "dir:back" | "dir:pause" | "dir:forward" => "dir".into(),
        "panel:comp:Composition:Master" => "comp:master".into(),
        "panel:comp:Composition:Speed" => "comp:speed".into(),
        "panel:comp:Composition:Beat Snap" => "comp:beatsnap".into(),
        "panel:comp:Crossfader:Phase" => "xf:phase".into(),
        "panel:comp:Crossfader:Curve" => "xf:curve".into(),
        _ => {
            if let Some(dial) = name.strip_prefix("panel:comp:Dashboard:") {
                // the fader of a dial ends with its name, its other parts with one word more
                let (i, rest) = dial.split_once(':')?;
                let dial = s.comp.dashboard.get(digits(i)?)?;
                return (rest == dial.name).then(|| format!("dash:{i}"));
            }
            let what = match name.strip_prefix("panel:layer:") {
                Some("Layer:Master") => "master",
                Some("Layer:Video Opacity") => "opacity",
                Some("Layer:Volume") => "volume",
                Some("Layer:Blend Mode") => "blend",
                Some("Layer:Auto Size") => "autosize",
                Some("Autopilot:Target") => "autopilot",
                _ => {
                    let what = match name.strip_prefix("panel:group:Group:")? {
                        "Master" => "master",
                        "Video Opacity" => "opacity",
                        _ => return None,
                    };
                    let id = M::group_of(&s.comp, panels::layer_in_view(s)).map(|g| g.id.clone());
                    let id = if let Selection::Group(id) = &s.sel { Some(id.clone()) } else { id }?;
                    return Some(format!("group:{}:{what}", s.comp.groups.iter().position(|g| g.id == id)?));
                }
            };
            format!("layer:{}:{what}", panels::layer_in_view(s))
        }
    })
}

/// Outline what can be picked, with the shortcuts it has.
pub fn marks(ui: &Ui, cx: &Cx) {
    let Some(kind) = cx.s.learn.kind else { return };
    let labels = cx.s.labels(&[kind]);
    for (t, r, small) in cx.marks.borrow().iter().filter(|m| m.1.is_positive()) {
        let on = cx.s.learn.target.as_ref() == Some(t);
        if on {
            fill(ui, *r, accent().gamma_multiply(0.35));
        }
        frame(ui, *r, if on { 2.0 } else { 1.0 }, accent().gamma_multiply(if on { 1.0 } else { 0.45 }));
        if let Some(text) = labels.get(t).filter(|_| !small) {
            let text = [("shift + ", "⇧"), ("cursor left", "←"), ("cursor right", "→"), ("cursor up", "↑"), ("cursor down", "↓"), ("spacebar", "space")].iter().fold(text.clone(), |t, (long, short)| t.replace(long, short));
            let w = (text_width(ui, &text, 10.0) + 11.0).min(r.width());
            // at the right, where it covers no name; the picture of a clip has its own signs there
            let x = if t.starts_with("clip:") { r.left() } else { r.right() - w };
            let tag = rect(x, r.top(), w, 12.0_f32.min(r.height()));
            fill(ui, tag, BLACK);
            label(ui, tag, &text, medium(10.0), accent(), Align2::CENTER_CENTER);
        }
    }
}

/// The Shortcuts menu at the top.
pub fn menu(ui: &mut Ui, cx: &Cx) {
    let now = cx.s.learn.kind;
    for kind in Kind::ALL {
        let name = if kind == Kind::Key { "keyboard" } else { kind.label() };
        if cx.item_as(ui, &format!("Edit {name} shortcuts"), if kind == Kind::Key { "⇧⌘K" } else { "" }, now == Some(kind), true) {
            cx.state(move |s, st| if now == Some(kind) { s.stop_learning() } else { start(s, st, kind) });
        }
    }
    cx.menu_line(ui);
    if cx.item_as(ui, "Finish editing", "Esc", false, now.is_some()) {
        cx.act(|s| s.stop_learning());
    }
}

// ---------- the panel ----------
/// The shortcuts of the picked control, and the list of all of them.
pub fn panel(ui: &mut Ui, cx: &Cx, r: Rect, kind: Kind) {
    let mut head = rect(r.left(), r.top(), r.width(), 24.0);
    fill(ui, head, CELL);
    if cx.button(ui, "learn:done", cut_right(&mut head, 50.0).shrink(2.0), Face::Text("Done"), Look::new(5.0).on(true, accent()), "") {
        cx.act(|s| s.stop_learning());
    }
    let menu = cx.button_response(ui, "learn:presets", cut_right(&mut head, 62.0).shrink(2.0), Face::Text("Presets"), Look::new(4.8), "");
    egui::Popup::menu(&menu).show(|ui| preset_menu(ui, cx, kind));
    label(ui, head, &format!("{} shortcuts", kind.label()), medium(12.0), TEXT, Align2::LEFT_CENTER);

    let list = cx.s.settings.shortcuts.of(kind);
    cx.steps.set(Steps::None); // shortcuts are preferences: not a step to undo in the show
    scroll(ui, Rect::from_min_max(pos2(r.left(), r.top() + 25.0), r.max), "learn", |ui| {
        let mut p = Rows::new(cx, ui, Of::Comp, "learn");
        match &cx.s.learn.target {
            None => p.hint("Click a control that is outlined, then press a key, move a MIDI control, move a fader of the lighting desk or send an OSC message.", DIM),
            Some(t) => {
                p.section(&target_label(t, &cx.s.comp), "Picked");
                if list.iter().all(|b| b.target != *t) {
                    p.hint("No shortcut yet. Use the key or control you want for it.", DIM);
                }
                p.hide = false;
                for (i, b) in list.iter().enumerate().filter(|(_, b)| b.target == *t) {
                    binding(&mut p, kind, i, b);
                }
            }
        }
        p.section(&format!("All {} shortcuts ({})", kind.label(), list.len()), "All");
        if p.hide {
            return;
        }
        let mut all: Vec<(String, usize)> = list.iter().enumerate().map(|(i, b)| (target_label(&b.target, &cx.s.comp), i)).collect();
        all.sort_by_cached_key(|a| in_order(&a.0));
        for (name, i) in all {
            let b = &list[i];
            let twice = list.iter().filter(|o| o.src == b.src).count() > 1;
            let Some(line) = p.room(20.0) else { continue };
            let res = cx.area(p.ui, &format!("learn:list:{i}"), line, Sense::click());
            if res.hovered() || cx.s.learn.target.as_ref() == Some(&b.target) {
                fill(p.ui, line, HOVER);
            }
            let mut at = line;
            label(p.ui, cut_left(&mut at, 96.0), &source_label(&b.src), medium(11.5), if twice { RED } else { accent() }, Align2::RIGHT_CENTER);
            label(p.ui, at, &name, font(12.0), TEXT, Align2::LEFT_CENTER);
            if res.clicked() {
                let t = b.target.clone();
                cx.act(move |s| s.learn_target(&t));
            }
            if twice {
                res.on_hover_text("Used on more than one control");
            }
        }
    });
    cx.steps.set(Steps::Show);
}

/// "Layer 2" before "Layer 10".
fn in_order(name: &str) -> String {
    let mut out = String::new();
    let mut number = String::new();
    for c in name.to_lowercase().chars().chain([' ']) {
        if c.is_ascii_digit() {
            number.push(c);
        } else {
            out += &if number.is_empty() { String::new() } else { format!("{number:0>8}") };
            number.clear();
            out.push(c);
        }
    }
    out
}

/// Change one shortcut.
fn on<A>(kind: Kind, i: usize, f: impl FnOnce(&mut Binding, A) + 'static) -> impl FnOnce(&mut Session, A) + 'static {
    move |s, v| done(s.settings.shortcuts.of_mut(kind).get_mut(i).map(|b| f(b, v)))
}

fn binding(p: &mut Rows, kind: Kind, i: usize, b: &Binding) {
    let cx = p.cx;
    p.part = format!("{i}");
    let Some(mut r) = p.room(24.0) else { return };
    fill(p.ui, r, PANEL2);
    if cx.button(p.ui, &p.name("delete"), cut_right(&mut r, 22.0).shrink(2.0), Face::Cross, Look::new(3.4).eject(), "Delete this shortcut") {
        cx.act(move |s| {
            s.settings.shortcuts.of_mut(kind).remove(i);
            s.learn.again = None;
        });
    }
    let waiting = cx.s.learn.again == Some(i);
    if cx.button(p.ui, &p.name("relearn"), cut_right(&mut r, 56.0).shrink(2.0), Face::Text("Relearn"), Look::new(4.6).on(waiting, accent()), "The next key or control takes the place of this one; the settings stay") {
        cx.act(move |s| {
            s.learn.again = (!waiting).then_some(i);
            s.status = "Now press the new key or move the new control.".into();
        });
    }
    if cx.button(p.ui, &p.name("duplicate"), cut_right(&mut r, 64.0).shrink(2.0), Face::Text("Duplicate"), Look::new(4.6), "A second shortcut for this control, with settings of its own") {
        cx.act(move |s| {
            let list = s.settings.shortcuts.of_mut(kind);
            list.insert(i + 1, list[i].clone());
            s.learn.again = Some(i + 1);
            s.status = "Press the key or move the control for the second shortcut.".into();
        });
    }
    label(p.ui, r, &source_label(&b.src), medium(12.0), accent(), Align2::LEFT_CENTER);

    let t = cx.s.resolve(b).unwrap_or_else(|| b.target.clone());
    let (note, cc) = (b.src.starts_with("midi:n"), b.src.starts_with("midi:c") || matches!(kind, Kind::Dmx | Kind::Osc));
    let button = b.mode.as_deref() == Some("Button");
    let moves = cc && !button;

    if b.target.starts_with("clip:") || b.target.starts_with("layer:") {
        let names: Vec<&str> = SCOPES.iter().map(|x| x.1).collect();
        let now = SCOPES.iter().position(|x| Some(x.0) == b.scope.as_deref()).unwrap_or(0);
        p.pick_nth("Target", &names, now, "By Position: whatever is in this place. This: follows it when it is moved.", move |s, n| {
            let Some(target) = s.settings.shortcuts.of(kind).get(i).map(|b| b.target.clone()) else { return };
            let id = s.follow(&target);
            let b = &mut s.settings.shortcuts.of_mut(kind)[i];
            b.scope = Some(SCOPES[n].0.into());
            b.follows = id.filter(|_| SCOPES[n].0 == "this");
        });
    }
    let piano = |p: &mut Rows, turned: bool| {
        p.check("Piano", "on only while the key is held", b.piano, on(kind, i, |b, v| b.piano = v));
        if b.piano && turned {
            p.check("Invert", "off while the key is held", b.invert, on(kind, i, |b, v| b.invert = v));
        }
    };
    if let Some(items) = cx.s.items(&t) {
        if moves {
            return p.hint("The control runs through every option.", DIM);
        }
        let names: Vec<String> = ITEMS.iter().map(|x| x.1.to_string()).chain(items.iter().map(|v| item_name(cx.s, &t, v))).collect();
        let names: Vec<&str> = names.iter().map(|n| &**n).collect();
        let now = match &b.item {
            None => 0,
            Some(v) => items.iter().position(|x| x == v).map(|n| n + ITEMS.len()).or_else(|| ITEMS.iter().position(|x| *v == x.0)).unwrap_or(0),
        };
        p.pick_nth("Mode", &names, now, "", on(kind, i, move |b, n: usize| b.item = Some(ITEMS.get(n).map_or_else(|| items[n - ITEMS.len()].clone(), |x| x.0.into()))));
        return piano(p, false);
    }
    if is_toggle(&t) {
        return piano(p, true);
    }
    if !is_fader(&t) {
        return p.hint("Acts when it is pressed.", DIM);
    }
    if cc {
        let now = b.mode.as_deref().filter(|m| CC_MODES.contains(m)).unwrap_or("Absolute");
        p.pick("Mode", CC_MODES, now, "Relative: for knobs without an end. Fake Relative: a knob with an end that moves the value from where it is.", on(kind, i, |b, v| b.mode = Some(v)));
    }
    if moves {
        if matches!(b.mode.as_deref(), Some("Relative" | "Fake Relative")) {
            let steps = on_number(kind, i, |b, v| b.steps = Some(v));
            p.number_with(num("Steps", "", 2.0, 1024.0, 127.0).step(1.0).shown(1.0, 0, "").still(), b.steps.unwrap_or(127.0), steps);
            p.check("Loop", "go on at the other end", b.looping, on(kind, i, |b, v| b.looping = v));
        }
        p.check("Invert", "the other way round", b.invert, on(kind, i, |b, v| b.invert = v));
    } else if cc {
        piano(p, true);
    } else {
        let modes: Vec<&str> = BUTTON_MODES.iter().copied().filter(|m| (*m != "Velocity" || note) && (*m != "Mouse" || kind == Kind::Key)).collect();
        let now = b.mode.as_deref().filter(|m| modes.contains(m)).unwrap_or("Toggle");
        p.pick("Button", &modes, now, "Toggle: between the two ends. Value: go to one. Mouse: move the mouse while the key is held.", on(kind, i, |b, v: String| b.mode = (v != "Toggle").then_some(v)));
        match now {
            "Toggle" => piano(p, true),
            "Value" => p.check("Invert", "go to the lower end", b.invert, on(kind, i, |b, v| b.invert = v)),
            "Mouse" => {
                let ways = ["Horizontal", "Vertical"];
                p.seg("Mouse", &ways, usize::from(b.axis.as_deref() == Some(ways[1])), "", on(kind, i, move |b, n: usize| b.axis = Some(ways[n].into())));
            }
            _ => {}
        }
    }
    p.number_with(num("From", "", 0.0, 1.0, 0.0).still(), b.min.unwrap_or(0.0), on_number(kind, i, |b, v| b.min = Some(v)));
    p.number_with(num("To", "", 0.0, 1.0, 1.0).still(), b.max.unwrap_or(1.0), on_number(kind, i, |b, v| b.max = Some(v)));
}

fn on_number(kind: Kind, i: usize, f: fn(&mut Binding, f64)) -> impl Fn(&mut Session, f64) + Clone + 'static {
    move |s, v| done(s.settings.shortcuts.of_mut(kind).get_mut(i).map(|b| f(b, v)))
}

/// One of the things a control can be, as a person would call it.
fn item_name(s: &Session, t: &str, v: &Value) -> String {
    if let Some(text) = v.as_str() {
        return text.into();
    }
    let n = v.as_u64().unwrap_or(0) as usize;
    match fits("layer:#:clipselect", t, ':') {
        Some(l) => M::clip_at(&s.comp, s.comp.deck, l[0], n).map_or_else(|| format!("Column {}", n + 1), |c| c.name.clone()),
        None if t == "deck:select" => s.comp.decks[n].name.clone(),
        None if t == "column:select" => target_label(&format!("column:{n}"), &s.comp),
        None => match v.as_i64() {
            Some(1) => "Forward",
            Some(-1) => "Backward",
            _ => "Pause",
        }
        .into(),
    }
}

// ---------- presets ----------
fn folder(kind: Kind) -> String {
    format!("Shortcuts/{}", kind.label())
}

fn preset_menu(ui: &mut Ui, cx: &Cx, kind: Kind) {
    let use_list = |list: Vec<Binding>, what: String| {
        cx.act(move |s| {
            *s.settings.shortcuts.of_mut(kind) = list;
            s.learn.again = None;
            s.status = what;
        });
    };
    if cx.item(ui, "New (clear all)") {
        use_list(vec![], format!("Removed all {} shortcuts.", kind.label()));
    }
    presets::save_items(ui, cx, &folder(kind), "My shortcuts", move |s| serde_json::to_value(s.settings.shortcuts.of(kind)).unwrap_or_default());
    cx.menu_line(ui);
    cx.menu_head(ui, "Load");
    if kind == Kind::Key && cx.item(ui, "Default (built in)") {
        use_list(default_keys(), "Loaded Arena's default keys.".into());
    }
    if kind == Kind::Midi && cx.item(ui, "APC mini mk2 (built in)") {
        let apc = apc_mini_mk2();
        let mut list: Vec<Binding> = cx.s.settings.shortcuts.midi.iter().filter(|b| apc.iter().all(|a| a.src != b.src)).cloned().collect();
        list.extend(apc);
        use_list(list, "Loaded the APC mini mk2: 64 clip pads, 8 faders, layer and column buttons.".into());
    }
    presets::load_items(ui, cx, &folder(kind), move |s, _, v| {
        *s.settings.shortcuts.of_mut(kind) = serde_json::from_value(v).map_err(|e| e.to_string())?;
        Ok(())
    });
}
