//! The window in which a parameter is animated: what drives it, its range, and its envelope.
use super::rows::*;
use super::*;
use crate::rules::anim::{Anim, BANDS, MODES, PLAY_MODES};
use crate::rules::envelope::{preset, Envelope, CURVES, EASES, PRESETS};
use egui::{pos2, vec2, Sense, Stroke};

/// The open window.
pub struct Open {
    p: Param,
    /// The point of the envelope that is selected, and whether it is being dragged.
    point: usize,
    drag: bool,
}

const LENGTHS: [f64; 8] = [0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0];

pub fn beats(b: f64) -> String {
    match b {
        b if b < 1.0 => format!("1/{} beat", 1.0 / b),
        1.0 => "1 beat".into(),
        _ => format!("{b} beats"),
    }
}

/// Open the window; a parameter that isn't animated yet gets an animation over its whole range.
pub fn open(cx: &Cx, p: Param) {
    cx.state(move |s, st| {
        if p.of.anims(&s.comp, p.fx.as_deref()).is_none_or(|a| !a.contains_key(&p.key)) {
            st.remember(s);
            if let Some(t) = p.of.target(&mut s.comp, p.fx.as_deref()) {
                t.anims().get_or_insert_default().insert(p.key.clone(), Anim::new(p.min, p.max));
            }
        }
        st.anim = Some(Open { p, point: 0, drag: false });
    });
}

/// Let a parameter follow a dial.
pub fn follow(s: &mut Session, p: &Param, dash: &Of, i: usize) {
    if let Some(t) = p.of.target(&mut s.comp, p.fx.as_deref()) {
        let mut a = Anim::new(p.min, p.max);
        (a.mode, a.link, a.dash_id) = ("dashboard".into(), i, Some(dash.id().into()));
        t.anims().get_or_insert_default().insert(p.key.clone(), a);
    }
    if let Some(d) = dash.dial_mut(&mut s.comp, i) {
        if d.name == format!("Link {}", i + 1) {
            d.name = p.label.clone();
        }
        s.status = format!("{} now follows the dial \"{}\".", p.label, d.name);
    }
}

fn change(s: &mut Session, p: &Param, f: impl FnOnce(&mut Anim)) {
    if let Some(a) = p.of.target(&mut s.comp, p.fx.as_deref()).and_then(|t| t.anims().as_mut()?.get_mut(&p.key)) {
        f(a);
    }
}

/// `above`: it opens over the grid, so the row it was opened from stays in view.
pub fn window(ui: &Ui, cx: &Cx, above: f32) {
    let Some(open) = &cx.st.anim else { return };
    let (p, comp) = (&open.p, &cx.s.comp);
    // the clip or the effect is gone, or the animation was undone
    let Some(a) = p.of.anims(comp, p.fx.as_deref()).and_then(|a| a.get(&p.key)) else {
        return cx.state(|_, st| st.anim = None);
    };
    let frame = egui::Frame::window(&ui.ctx().global_style()).inner_margin(10.0);
    egui::Window::new(format!("Animate {}", p.label)).id(egui::Id::unique("animate")).frame(frame).collapsible(false).resizable(false).pivot(egui::Align2::CENTER_BOTTOM).default_pos(pos2(ui.ctx().content_rect().center().x, above)).show(ui.ctx(), |ui| {
        ui.set_width(480.0);
        let mut w = Rows::new(cx, ui, p.of.clone(), "anim");
        settings(&mut w, open, a);
        envelope(&mut w, open, a);
        w.ui.add_space(6.0);
        if let Some(mut r) = w.room(24.0) {
            if w.end_button(&mut r, "Done", "") {
                cx.state(|_, st| st.anim = None);
            }
            if cx.button(w.ui, "anim:remove", cut_left(&mut r, 130.0), Face::Text("Remove animation"), Look::new(4.8).eject(), "") {
                let p = p.clone();
                cx.state(move |s, st| {
                    st.remember(s);
                    if let Some(anims) = p.of.target(&mut s.comp, p.fx.as_deref()).map(|t| t.anims()) {
                        if let Some(a) = anims {
                            a.remove(&p.key);
                        }
                        if anims.as_ref().is_some_and(|a| a.is_empty()) {
                            *anims = None;
                        }
                    }
                    st.anim = None;
                });
            }
        }
    });
}

fn settings(w: &mut Rows, open: &Open, a: &Anim) {
    let (p, comp) = (&open.p, &w.cx.s.comp);
    fn on<A: 'static>(p: &Param, f: fn(&mut Anim, A)) -> impl Fn(&mut Session, A) + Clone + 'static {
        let p = p.clone();
        move |s, v| change(s, &p, |a| f(a, v))
    }
    fn names(list: &'static [(&'static str, &'static str)]) -> Vec<&'static str> {
        list.iter().map(|m| m.1).collect()
    }
    let at = |list: &[(&str, &str)], v: &str| list.iter().position(|m| m.0 == v).unwrap_or(0);

    w.pick_nth("Driven by", &names(MODES), at(MODES, &a.mode), "", on(p, |a, i: usize| a.mode = MODES[i].0.into()));
    if let Some(mut r) = w.line("Range", 23.0) {
        let unit = p.unit;
        for (word, v, max) in [("from", a.min, false), ("to", a.max, true)] {
            label(w.ui, cut_left(&mut r, 34.0), word, font(12.0), DIM, egui::Align2::CENTER_CENTER);
            let (p, shown) = (p.clone(), v * unit);
            w.cx.field(w.ui, &format!("anim:{word}"), cut_left(&mut r, 62.0), shown, &format!("{}", (shown * 100.0).round() / 100.0), font(12.0), INSET, "Click to type", move |s, v| change(s, &p, |a| *(if max { &mut a.max } else { &mut a.min }) = v / unit));
        }
        if w.cx.button(w.ui, "anim:full", cut_left(&mut r, 38.0), Face::Text("Full"), Look::new(4.8), "The whole range of the parameter") {
            let p = p.clone();
            w.cx.edit(move |s| change(s, &p, |a| (a.min, a.max) = (p.min, p.max)));
        }
    }
    let seconds = |n: Num<'static>| n.still().shown(1.0, 2, " s");
    match &*a.mode {
        "timeline" => done(w.number_with(seconds(num("Duration", "", 0.1, 60.0, 4.0).step(0.1)), a.duration, on(p, |a, v| a.duration = v))),
        "bpm" => {
            let list = LENGTHS.map(beats);
            w.pick_nth("Length", &list.each_ref().map(|s| &**s), LENGTHS.iter().position(|b| *b == a.beats).unwrap_or(usize::MAX), "", on(p, |a, i: usize| a.beats = LENGTHS[i]));
        }
        "audio" => {
            w.pick_nth("Band", &names(BANDS), at(BANDS, &a.band), "", on(p, |a, i: usize| a.band = BANDS[i].0.into()));
            w.number_with(num("Gain", "", 0.0, 8.0, 1.0).still(), a.gain, on(p, |a, v| a.gain = v));
            w.number_with(seconds(num("Fall", "", 0.01, 3.0, 0.3)), a.fall, on(p, |a, v| a.fall = v));
        }
        "dashboard" => {
            let of = match a.dash_id.as_deref() {
                Some(id) if comp.groups.iter().any(|g| g.id == id) => Of::Group(id.into()),
                Some(id) if comp.layers.iter().any(|l| l.id == id) => Of::Layer(id.into()),
                Some(id) => Of::Clip(id.into()),
                None => Of::Comp,
            };
            let dials: Vec<&str> = of.dials(comp).unwrap_or(&comp.dashboard).iter().map(|d| &*d.name).collect();
            w.pick_nth("Dial", &dials, a.link, "", on(p, |a, i: usize| a.link = i));
        }
        _ => {}
    }
    if matches!(&*a.mode, "timeline" | "bpm") {
        w.pick_nth("Play Mode", &names(PLAY_MODES), at(PLAY_MODES, &a.play_mode), "", on(p, |a, i: usize| a.play_mode = PLAY_MODES[i].0.into()));
    }
    w.seg("Direction", &["Forward", "Backward"], usize::from(a.direction < 0), "", on(p, |a, i: usize| a.direction = if i == 0 { 1 } else { -1 }));
}

fn envelope(w: &mut Rows, open: &Open, a: &Anim) {
    let (cx, p) = (w.cx, &open.p);
    w.hint("Envelope: click to add a point, drag to move it, right-click to remove it.", DIM);
    let Some(r) = w.room(170.0) else { return };
    let ui = &mut *w.ui;
    let res = cx.area(ui, "anim:envelope", r, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::Crosshair);
    fill(ui, r, INSET);
    let inner = r.shrink(8.0);
    let at = |x: f64, y: f64| pos2(inner.left() + x as f32 * inner.width(), inner.bottom() - y as f32 * inner.height());
    for i in 0..=4 {
        let k = f64::from(i) / 4.0;
        ui.painter().line_segment([at(k, 0.0), at(k, 1.0)], Stroke::new(1.0, CELL));
        ui.painter().line_segment([at(0.0, k), at(1.0, k)], Stroke::new(1.0, CELL));
    }
    ui.painter().line((0..=240).map(|i| f64::from(i) / 240.0).map(|x| at(x, a.env.eval(x))).collect(), Stroke::new(2.0, accent()));
    for (i, q) in a.env.points.iter().enumerate() {
        fill(ui, Rect::from_center_size(at(q.x, q.y), vec2(8.0, 8.0)), if i == open.point { TEXT } else { accent() });
    }
    if let Some(m) = res.interact_pointer_pos().or(res.hover_pos()) {
        let (x, y) = (f64::from(((m.x - inner.left()) / inner.width()).clamp(0.0, 1.0)), f64::from(((inner.bottom() - m.y) / inner.height()).clamp(0.0, 1.0)));
        let hit = a.env.points.iter().position(|q| (at(q.x, q.y) - m).abs().max_elem() < 8.0);
        let p = p.clone();
        if pressed(ui, &res) {
            cx.state(move |s, st| {
                st.remember(s);
                let mut point = hit;
                change(s, &p, |a| done(point.get_or_insert_with(|| a.env.add(x, y))));
                if let Some(o) = &mut st.anim {
                    (o.point, o.drag) = (point.unwrap_or(0), true);
                }
            });
        } else if open.drag && ui.input(|i| i.pointer.primary_down()) {
            let point = open.point;
            cx.act(move |s| change(s, &p, |a| done(a.env.move_point(point, x, y))));
        } else if let (true, Some(i)) = (res.secondary_clicked(), hit) {
            if i > 0 && i + 1 < a.env.points.len() {
                cx.state(move |s, st| {
                    st.remember(s);
                    change(s, &p, |a| done(a.env.remove(i)));
                    st.anim.iter_mut().for_each(|o| o.point = 0);
                });
            }
        }
    }
    if open.drag && !ui.input(|i| i.pointer.primary_down()) {
        cx.state(|_, st| st.anim.iter_mut().for_each(|o| o.drag = false));
    }

    // the easing after the selected point, and whole shapes
    let point = open.point;
    if let (Some(q), Some(mut r)) = (a.env.points.get(point), w.line("After the point", 23.0)) {
        let set = |f: fn(&mut crate::rules::envelope::Point, String)| {
            let p = p.clone();
            move |s: &mut Session, v: String| change(s, &p, |a| done(a.env.points.get_mut(point).map(|q| f(q, v))))
        };
        cx.choice(w.ui, "anim:ease", cut_left(&mut r, 90.0), EASES, &q.ease, 12.0, "", set(|q, v| q.ease = v));
        cx.choice(w.ui, "anim:curve", cut_left(&mut r, 90.0), CURVES, &q.curve, 12.0, "", set(|q, v| q.curve = v));
    }
    if let Some(mut r) = w.line("Shape", 23.0) {
        let saved = &cx.s.settings.envelopes;
        let list: Vec<&str> = PRESETS.iter().copied().chain(saved.keys().map(|k| &**k)).collect();
        if let Some(i) = cx.choose(w.ui, "anim:shape", cut_left(&mut r, 182.0), &list, "Presets…", 12.0, "") {
            let env: Envelope = if i < PRESETS.len() { preset(list[i]) } else { saved[list[i]].clone() };
            let p = p.clone();
            cx.state(move |s, st| {
                st.remember(s);
                change(s, &p, |a| a.env = env);
                st.anim.iter_mut().for_each(|o| o.point = 0);
            });
        }
        if cx.button(w.ui, "anim:save", cut_left(&mut r, 50.0), Face::Text("Save…"), Look::new(4.8), "Keep this envelope for other parameters") {
            let env = a.env.clone();
            cx.ask("Envelope name", "My envelope", move |s, _, name| done(s.settings.envelopes.insert(name, env)));
        }
    }
}
