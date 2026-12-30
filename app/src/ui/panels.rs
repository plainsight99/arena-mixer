//! The properties of the composition, a group and a layer.
use super::rows::*;
use super::*;
use crate::rules::settings::Placement;
use crate::rules::constants as K;
use crate::rules::types::{new_dashboard, Dial, Group, Layer};
use egui::{pos2, vec2, Sense};
use serde_json::{json, Map, Value};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Tab {
    #[default]
    Comp,
    Group,
    Layer,
}

pub fn tab(ui: &Ui, cx: &Cx, name: &str, r: Rect, text: &str, on: bool) -> bool {
    let look = if on { Look::new(5.2).bg(PANEL) } else { Look { fg: DIM, ..Look::new(5.2).bg(PANEL2) } };
    cx.button(ui, name, r, Face::Text(text), look, "")
}

/// A list that scrolls inside `r`.
pub fn scroll(ui: &mut Ui, r: Rect, id: &str, f: impl FnOnce(&mut Ui)) {
    inside(ui, r, |ui| {
        ui.set_clip_rect(r.intersect(ui.clip_rect()));
        egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            f(ui);
        });
    });
}

/// The layer whose properties are shown.
pub fn layer_in_view(s: &Session) -> usize {
    let l = match &s.sel {
        Selection::Layer(l) | Selection::Clip(l, _) => *l,
        Selection::Group(id) => M::group_members(&s.comp, id).first().copied().unwrap_or(0),
        Selection::Comp => 0,
    };
    l.min(s.comp.layers.len() - 1)
}

fn group_in_view(s: &Session) -> Option<&Group> {
    match &s.sel {
        Selection::Group(id) => s.comp.groups.iter().find(|g| g.id == *id),
        _ => M::group_of(&s.comp, layer_in_view(s)),
    }
}

pub fn draw(ui: &mut Ui, cx: &Cx, r: Rect) {
    fill(ui, r, PANEL);
    let group = group_in_view(cx.s);
    let mut tabs = vec![(Tab::Comp, "Composition"), (Tab::Layer, "Layer")];
    if group.is_some() {
        tabs.insert(1, (Tab::Group, "Group"));
    }
    let now = if cx.st.tab == Tab::Group && group.is_none() { Tab::Layer } else { cx.st.tab };
    let w = r.width() / tabs.len() as f32;
    for (i, (t, name)) in tabs.into_iter().enumerate() {
        if tab(ui, cx, &format!("tab:{name}"), rect(r.left() + i as f32 * w, r.top(), w - 1.0, 24.0), name, t == now) {
            cx.state(move |_, st| st.tab = t);
        }
    }
    let body = Rect::from_min_max(pos2(r.left(), r.top() + 25.0), r.max);
    let (id, of) = match (now, group) {
        (Tab::Group, Some(g)) => ("group", Of::Group(g.id.clone())),
        (Tab::Comp, _) => ("comp", Of::Comp),
        _ => ("layer", Of::Layer(cx.s.comp.layers[layer_in_view(cx.s)].id.clone())),
    };
    scroll(ui, body, id, |ui| {
        let mut p = Rows::new(cx, ui, of.clone(), &format!("panel:{id}"));
        match (now, group) {
            (Tab::Group, Some(g)) => group_panel(&mut p, g),
            (Tab::Comp, _) => comp_panel(&mut p),
            _ => layer_panel(&mut p),
        }
    });
    effects::take(ui, cx, body, &of);
}

const COMP_SIZE: (f64, f64) = (16.0, 7680.0);

fn set_size(c: &mut Comp, i: usize, v: f64) {
    *(if i == 0 { &mut c.width } else { &mut c.height }) = v.min(if i == 0 { 7680.0 } else { 4320.0 });
}

fn comp_panel(p: &mut Rows) {
    let cx = p.cx;
    let c = &cx.s.comp;
    p.section(&format!("{} ({} × {}, {} bpc)", c.name, c.width, c.height, c.bit_depth), "Composition");
    let f = p.on(|c: &mut Comp, v| c.name = v);
    p.text("Name", &c.name, 1, f);
    p.number(num("Master", "master", 0.0, 1.0, 1.0).tip("Fade all output to black"), c.master);
    p.number(num("Speed", "speed", 0.0, K::MASTER_SPEED_MAX, 1.0).tip("Speed all the clips up or down"), c.speed);
    p.number(num("Volume", "volume", 0.0, 1.0, 1.0).still(), c.volume);
    let f = p.on(|c: &mut Comp, v| c.bypass = v);
    p.check("Bypass", "output black", c.bypass, f);
    let f = p.on(|c: &mut Comp, v| c.description = v);
    p.text("Description", &c.description, 3, f);
    let snaps: Vec<&str> = K::BEAT_SNAPS.iter().map(|b| b.0).collect();
    let f = p.on(|c: &mut Comp, v| c.beat_snap = v);
    p.pick("Beat Snap", &snaps, &c.beat_snap, "", f);
    let f = p.on(|c: &mut Comp, v| c.trigger_style = v);
    p.pick("Trigger Style", K::TRIGGER_STYLES, &c.trigger_style, "What a click on a clip does", f);
    let f = p.on(|c: &mut Comp, v| c.clip_target = v);
    p.pick("Clip Target", K::CLIP_TARGETS, &c.clip_target, "Own Layer: a clip plays in its own layer. Active Layer: in the selected layer. Free Layer: in a layer that is empty.", f);
    let sizes: Vec<String> = K::COMP_SIZES.iter().map(|(w, h)| format!("{w} × {h}")).collect();
    let list: Vec<&str> = sizes.iter().map(|s| &**s).collect();
    let now = format!("{} × {}", c.width, c.height);
    let f = p.on(|c: &mut Comp, i: usize| (c.width, c.height) = (K::COMP_SIZES[i].0.into(), K::COMP_SIZES[i].1.into()));
    if let Some(r) = p.line("Size", 23.0) {
        if let Some(i) = cx.choose(p.ui, &p.name("Size"), r, &list, if sizes.contains(&now) { &now } else { "Custom" }, 12.0, "") {
            cx.edit(move |s| f(s, i));
        }
    }
    p.pair("Width / Height", (c.width, c.height), COMP_SIZE, "", |s, i, v| set_size(&mut s.comp, i, v));
    let rates: Vec<String> = std::iter::once("Auto (monitor)".into()).chain(K::FRAME_RATES.iter().map(|f| format!("{f} fps"))).collect();
    let rate = c.frame_rate.as_f64().and_then(|v| K::FRAME_RATES.iter().position(|f| f64::from(*f) == v)).map_or(0, |i| i + 1);
    let f = p.on(|c: &mut Comp, i: usize| c.frame_rate = i.checked_sub(1).map_or(json!("Auto"), |i| K::FRAME_RATES[i].into()));
    p.pick_nth("Frame Rate", &rates.iter().map(|s| &**s).collect::<Vec<_>>(), rate, "Limits the frames per second. Auto follows the monitor.", f);
    let f = p.on(|c: &mut Comp, i: usize| c.bit_depth = K::BIT_DEPTHS[i]);
    p.pick_nth("Bit Depth", &["8 bits per channel", "16 bits per channel"], K::BIT_DEPTHS.iter().position(|b| *b == c.bit_depth).unwrap_or(0), "16 gives finer colour in complex mixes; the computer works considerably harder.", f);

    p.section("Crossfader", "Crossfader");
    p.number(num("Phase", "crossfader.phase", K::XF_MIN, K::XF_MAX, K::XF_DEFAULT), c.crossfader.phase);
    let f = p.on(|c: &mut Comp, v| c.crossfader.curve = v);
    p.pick("Curve", K::XF_CURVES, &c.crossfader.curve, "", f);
    let f = p.on(|c: &mut Comp, v| c.crossfader.behaviour = v);
    p.pick("Behaviour", K::XF_BEHAVIOURS, &c.crossfader.behaviour, "What the A and B buttons do", f);
    let f = p.on(|c: &mut Comp, v| c.crossfader.blend = v);
    p.pick("Blend Mode", K::BLENDS, &c.crossfader.blend, "The blend used to mix bus A and bus B together", f);

    p.section("Autopilot", "Autopilot");
    let a = &c.autopilot;
    let f = p.on(|c: &mut Comp, v| c.autopilot.target = v);
    p.pick("Target", K::COMP_AUTOPILOT, &a.target, "", f);
    if a.target == "Play Random Column" {
        let f = p.on(|c: &mut Comp, v| c.autopilot.random = v);
        p.pick("Random", K::AUTOPILOT_RANDOM, &a.random, RANDOM, f);
    }
    if a.target != "Off" {
        let f = p.on(|c: &mut Comp, v| c.autopilot.looping = v);
        p.check("Loop", "start over after the last column", a.looping, f);
        let f = p.on(|c: &mut Comp, v| c.autopilot.duration = v);
        p.pick("Next after", K::AUTOPILOT_DURATION, &a.duration, "", f);
        if matches!(&*a.duration, "Beats" | "Seconds") {
            p.number_with(num(&a.duration, "", 1.0, 64.0, 16.0).step(1.0).shown(1.0, 0, "").still(), a.amount, |s, v| s.comp.autopilot.amount = v);
        } else {
            p.hint("Moves on when that clip reaches its end (after its Autopilot loops).", DIM);
        }
    }

    p.section("Dashboard", "Dashboard");
    dials(p, &c.dashboard);

    p.section("Structure", "Structure");
    if let Some(i) = p.buttons("New", &["Layer", "Column", "Deck"].map(|t| (Face::Text(t), t, false)), "") {
        cx.edit(move |s| match i {
            0 => {
                let top = s.comp.layers.len();
                M::add_layer(&mut s.comp, &mut s.rt, &Default::default(), top);
            }
            1 => {
                let end = s.comp.columns.len();
                M::add_column(&mut s.comp, &mut s.rt, end);
            }
            _ => M::add_deck(&mut s.comp),
        });
    }
    effects::list(p, "Composition effects");
    effects::audio_list(p, "Audio effects", &c.audio_effects);
}

const RANDOM: &str = "Other never retriggers the current one, Any may, Bag plays every one once before reshuffling.";
const BUSES: [&str; 3] = ["Off", "Bus A", "Bus B"];

fn bus(now: Option<&str>) -> usize {
    match now {
        Some("A") => 1,
        Some("B") => 2,
        _ => 0,
    }
}

fn to_bus(i: usize) -> Option<String> {
    [None, Some("A".into()), Some("B".into())][i].clone()
}

fn group_panel(p: &mut Rows, g: &Group) {
    let cx = p.cx;
    p.section(&g.name, "Group");
    let f = p.on(|g: &mut Group, v| g.name = v);
    p.text("Name", &g.name, 1, f);
    p.number(num("Master", "master", 0.0, 1.0, 1.0).tip("Fade the whole group, picture and sound"), g.master);
    p.number(num("Video Opacity", "opacity", 0.0, 1.0, 1.0), g.opacity);
    let f = p.on(|g: &mut Group, v| g.blend = v);
    p.pick("Blend Mode", K::BLENDS, &g.blend, "How the flattened group is mixed with the rest of the composition", f);
    p.number(num("Speed", "speed", 0.0, K::MASTER_SPEED_MAX, 1.0).still().tip("Speed of the clips in this group"), g.speed);
    p.number(num("Volume", "volume", 0.0, 1.0, 1.0).still(), g.volume);
    let f = p.on(|g: &mut Group, i| g.bus = to_bus(i));
    p.seg("Crossfader", &BUSES, bus(g.bus.as_deref()), "", f);
    match p.buttons("Bypass / Solo", &[(Face::Text("Bypass"), "Bypass", g.bypass), (Face::Text("Solo"), "Solo", g.solo)], "") {
        Some(0) => p.edit(|g: &mut Group| g.bypass = !g.bypass),
        Some(_) => p.edit(|g: &mut Group| g.solo = !g.solo),
        None => {}
    }
    let f = p.on(|g: &mut Group, v| g.ignore_column_trigger = v);
    p.check("Ignore Column", "keep playing when a column is triggered", g.ignore_column_trigger, f);
    let f = p.on(|g: &mut Group, v| g.locked = v);
    p.check("Lock Content", "no ejecting or triggering in this group", g.locked, f);
    if let Some(mut r) = p.line("Layers", 23.0) {
        let id = g.id.clone();
        if p.end_button(&mut r, "Ungroup", "Keep the layers, without the group") {
            cx.edit(move |s| M::ungroup(&mut s.comp, &mut s.rt, &id));
        }
        let comp = &cx.s.comp;
        let names: Vec<String> = M::group_members(comp, &g.id).into_iter().map(|i| M::layer_name(comp, i)).collect();
        label(p.ui, r, &names.join(", "), font(12.0), DIM, egui::Align2::LEFT_CENTER);
    }
    let t = &g.transform;
    transform(p, [t.scale, t.x, t.y, t.rotation], &t.extra, None);
    own_dashboard(p);
    effects::list(p, "Group effects");
}

fn layer_panel(p: &mut Rows) {
    let cx = p.cx;
    let li = layer_in_view(cx.s);
    let lay = &cx.s.comp.layers[li];
    p.section(&M::layer_name(&cx.s.comp, li), "Layer");
    let f = p.on(|l: &mut Layer, v| l.name = v);
    p.text("Name", &lay.name, 1, f);
    p.number(num("Master", "master", 0.0, 1.0, 1.0).tip("Opacity and volume of the layer in one"), lay.master);
    p.number(num("Video Opacity", "opacity", 0.0, 1.0, 1.0).tip("What this looks like depends on the blend mode"), lay.opacity);
    let f = p.on(|l: &mut Layer, v| l.blend = v);
    p.pick("Blend Mode", K::BLENDS, &lay.blend, "", f);
    p.number(num("Volume", "volume", 0.0, 1.0, 1.0).still(), lay.volume);
    let f = p.on(|l: &mut Layer, i| l.bus = to_bus(i));
    p.seg("Crossfader", &BUSES, bus(lay.bus.as_deref()), "", f);
    match p.buttons("Bypass / Solo", &[(Face::Text("Bypass"), "Bypass", lay.bypass), (Face::Text("Solo"), "Solo", lay.solo)], "") {
        Some(0) => p.edit(|l: &mut Layer| l.bypass = !l.bypass),
        Some(_) => p.edit(|l: &mut Layer| l.solo = !l.solo),
        None => {}
    }
    let id = lay.id.clone();
    p.pair("Width / Height", (lay.width, lay.height), (0.0, 16384.0), "0 = composition", move |s, i, v| {
        if let Some(l) = Layer::find(&mut s.comp, &id) {
            *(if i == 0 { &mut l.width } else { &mut l.height }) = v;
        }
    });
    let f = p.on(|l: &mut Layer, v| l.auto_size = v);
    p.pick("Auto Size", K::AUTO_SIZES, &lay.auto_size, "Make all content fill, fit or stretch to the layer size. Off keeps each clip as it is.", f);

    let t = &lay.transform;
    transform(p, [t.scale, t.x, t.y, t.rotation], &t.extra, None);

    p.section("Transition", "Transition");
    p.number(num("Duration", "transition.duration", 0.0, K::TRANSITION_MAX, 0.0).shown(1.0, 1, " s").still(), lay.transition.duration);
    let f = p.on(|l: &mut Layer, v| l.transition.blend = v);
    p.pick("Blend", K::TRANSITION_BLENDS, &lay.transition.blend, "", f);

    p.section("Autopilot", "Autopilot");
    let f = p.on(|l: &mut Layer, v| l.autopilot = v);
    p.pick("Target", K::AUTOPILOT, &lay.autopilot, "", f);
    if lay.autopilot == "Play Random Clip" {
        let f = p.on(|l: &mut Layer, v| l.autopilot_random = v);
        p.pick("Random", K::AUTOPILOT_RANDOM, &lay.autopilot_random, RANDOM, f);
    }
    let f = p.on(|l: &mut Layer, v| l.skip_empty = v);
    p.check("Skip Empty", "jump over empty slots", lay.skip_empty, f);
    p.hint("When a clip has played its Autopilot loops, the layer plays the previous, next or a random clip.", DIM);

    p.section("Triggering", "Triggering");
    let f = p.on(|l: &mut Layer, v| l.trigger_style = v);
    p.pick("Trigger Style", K::LAYER_TRIGGER_STYLES, &lay.trigger_style, "", f);
    let f = p.on(|l: &mut Layer, v| l.ignore_column_trigger = v);
    p.check("Ignore Column", "keep playing when a column is triggered", lay.ignore_column_trigger, f);
    let f = p.on(|l: &mut Layer, v| l.fader_start = v);
    p.check("Fader Start", "restart the clip when faded up", lay.fader_start, f);
    let f = p.on(|l: &mut Layer, v| l.trigger_first = v);
    p.check("First clip on load", "play it when the composition opens", lay.trigger_first, f);
    let f = p.on(|l: &mut Layer, v| l.locked = v);
    p.check("Lock Content", "no ejecting or triggering other clips", lay.locked, f);

    p.section("Mask Layer", "Mask");
    let f = p.on(|l: &mut Layer, v| l.mask = v);
    p.pick("Mask Mode", K::MASK_MODES, &lay.mask, "All Below: the layer's black and white hide or show every layer below. One Below: only the layer right underneath.", f);
    own_dashboard(p);
    effects::list(p, "Layer effects");
}

/// Scale, position, rotation and anchor, with presets. `values`: scale, x, y, rotation.
pub fn transform(p: &mut Rows, values: [f64; 4], extra: &Map<String, Value>, opacity: Option<f64>) {
    let cx = p.cx;
    let (w, h) = (cx.s.comp.width, cx.s.comp.height);
    let anchor = |k: &str| extra.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    let mut r = p.section("Transform", "Transform");
    let of = p.of.clone();
    let put = move |s: &mut Session, v: &[(&'static str, f64)]| v.iter().for_each(|(k, v)| of.set(&mut s.comp, None, &format!("transform.{k}"), *v));
    if p.end_button(&mut r, "Reset", "Back to full size in the middle") {
        let put = put.clone();
        cx.edit(move |s| {
            put(s, &[("scale", 1.0), ("x", 0.0), ("y", 0.0), ("rotation", 0.0)]);
            if opacity.is_some() {
                put(s, &[("opacity", 1.0)]);
            }
        });
    }
    let menu = cx.button_response(p.ui, &p.name("presets"), cut_right(&mut r, 62.0), Face::Text("Presets"), Look::new(4.8), "");
    if let Some(o) = opacity {
        p.number(num("Opacity", "transform.opacity", 0.0, 1.0, 1.0), o);
    }
    let whole = |n: Num<'static>| n.step(1.0).shown(1.0, 0, "");
    p.number(num("Scale", "transform.scale", 0.0, 4.0, 1.0).step(0.01).shown(100.0, 0, " %"), values[0]);
    p.number(whole(num("Position X", "transform.x", -w, w, 0.0)), values[1]);
    p.number(whole(num("Position Y", "transform.y", -h, h, 0.0)), values[2]);
    p.number(num("Rotation", "transform.rotation", -180.0, 180.0, 0.0).step(1.0).shown(1.0, 0, "°"), values[3]);
    p.number(whole(num("Anchor X", "transform.ax", -w / 2.0, w / 2.0, 0.0)).still().tip("The point that scaling and rotation turn around, from the centre"), anchor("ax"));
    p.number(whole(num("Anchor Y", "transform.ay", -h / 2.0, h / 2.0, 0.0)).still(), anchor("ay"));

    let now = Placement { scale: values[0], x: values[1], y: values[2], rotation: values[3], ax: anchor("ax"), ay: anchor("ay") };
    egui::Popup::menu(&menu).show(|ui| {
        let saved = &cx.s.settings.transform_presets;
        for (name, v) in saved {
            if cx.item(ui, name) {
                let (put, v) = (put.clone(), *v);
                cx.edit(move |s| put(s, &[("scale", v.scale), ("x", v.x), ("y", v.y), ("rotation", v.rotation), ("ax", v.ax), ("ay", v.ay)]));
            }
        }
        if !saved.is_empty() {
            cx.menu_line(ui);
        }
        if cx.item(ui, "Save transform preset…") {
            cx.ask("Preset name", "My transform", move |s, _, name| done(s.settings.transform_presets.insert(name, now)));
        }
        if !saved.is_empty() {
            cx.submenu(ui, "Remove a preset", |ui| {
                for name in saved.keys() {
                    if cx.item_as(ui, name, "", false, true) {
                        let name = name.clone();
                        cx.act(move |s| done(s.settings.transform_presets.remove(&name)));
                    }
                }
            });
        }
    });
}

/// The dials. The name of a parameter dropped on one links it.
fn dials(p: &mut Rows, list: &[Dial]) {
    let (cx, of) = (p.cx, p.of.clone());
    if !p.hide {
        p.hint("Drag the name of any setting with a wave button onto a dial to link it. Double-click a dial's name to rename it.", DIM);
    }
    for (i, d) in list.iter().enumerate() {
        // names can be the same, so the dials go by their number
        let part = std::mem::replace(&mut p.part, format!("Dashboard:{i}"));
        let o = of.clone();
        let row = p.number_with(num(&d.name, "", 0.0, 1.0, 0.0).still(), d.value, move |s, v| done(o.dial_mut(&mut s.comp, i).map(|d| d.value = v)));
        p.part = part;
        let Some((r, name)) = row else { continue };
        if name.double_clicked() {
            let o = of.clone();
            cx.rename("Dashboard name", &d.name, move |s, v| done(o.dial_mut(&mut s.comp, i).map(|d| d.name = v)));
        }
        if let Some(param) = dropped::<Param>(p.ui, r, |_| true) {
            let o = of.clone();
            cx.edit(move |s| anim::follow(s, &param, &o, i));
        }
    }
}

/// A group, a layer or a clip can have a dashboard of its own.
pub fn own_dashboard(p: &mut Rows) {
    let (cx, of) = (p.cx, p.of.clone());
    let mut r = p.section("Dashboard", "Dashboard");
    let own = of.dials(&cx.s.comp);
    let (text, tip) = if own.is_some() { ("Remove", "") } else { ("Add", "Give this its own eight dashboard dials") };
    if p.end_button(&mut r, text, tip) {
        let (new, of) = (own.is_none().then(new_dashboard), of.clone());
        cx.edit(move |s| done(of.own_dials(&mut s.comp).map(|d| *d = new)));
    }
    if let Some(list) = own {
        dials(p, list);
    }
}

/// Something to say where there is nothing to set.
pub fn empty(ui: &mut Ui, text: &str) {
    ui.add_space(24.0);
    let g = ui.painter().layout(text.into(), font(12.0), DIM, ui.available_width() - 40.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
    ui.painter().galley(pos2(r.center().x - g.size().x / 2.0, r.top()), g, DIM);
}
