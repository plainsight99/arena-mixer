//! Below the grid: crossfader, decks and beat snap, then the tempo.
use super::grid::LEFT;
use super::*;
use crate::rules::constants as K;
use egui::{pos2, vec2, Align2, Sense, Shape, Stroke};

pub fn deck_bar(ui: &mut Ui, cx: &Cx, r: Rect) {
    let comp = &cx.s.comp;
    let at = |x: f32, w: f32| rect(r.left() + x, r.top(), w, r.height());
    fill(ui, at(0.0, LEFT - 4.0), PANEL2);
    let flat = Look::new(5.0).bg(PANEL2);
    let fader = cx.s.settings.show_crossfader;
    for (name, x, to) in [("A", 0.0, K::XF_MIN), ("B", 252.0, K::XF_MAX)].into_iter().filter(|_| fader) {
        let side = name.to_lowercase();
        let res = cx.button_response(ui, &format!("xf:{side}"), at(x, 28.0), Face::Text(name), flat, &format!("Fade to bus {name}"));
        if pressed(ui, &res) {
            cx.act(move |s| M::xf_press(&mut s.comp, &mut s.rt, to));
            cx.on_release(|s| M::xf_release(&mut s.comp, &mut s.rt));
        }
    }
    if fader {
        cx.fader(ui, "xf:phase", at(30.0, 220.0).shrink2(vec2(0.0, 4.0)), cx.now("comp", "crossfader.phase", comp.crossfader.phase), Fader { min: K::XF_MIN, max: K::XF_MAX, rest: K::XF_DEFAULT, ..ACROSS }, "Crossfader: put layers on bus A and B, then move it. Double-click for the middle.", |s, v| s.comp.crossfader.phase = v);
    }
    for (name, x, face, dir, tip) in [("column:prev", 284.0, Face::First, -1, "Trigger the previous column"), ("column:next", 314.0, Face::Last, 1, "Trigger the next column")] {
        if cx.button(ui, name, at(x, 29.0), face, flat, tip) {
            cx.act(move |s| M::step_column(&s.comp, &mut s.rt, dir));
        }
    }

    let snap = 190.0;
    let mut x = LEFT;
    for (i, deck) in comp.decks.iter().enumerate() {
        let w = ui.painter().layout_no_wrap(deck.name.clone(), font(12.5), TEXT).size().x + 36.0;
        if x + w > r.width() - snap - 30.0 {
            break;
        }
        let b = at(x, w);
        x += w + 1.0;
        let res = cx.area(ui, &format!("deck:{i}"), b, Sense::click()).on_hover_text("Double-click to rename");
        let on = i == comp.deck;
        fill(ui, b, if on { accent() } else if res.hovered() { HOVER } else { CELL });
        label(ui, b, &deck.name, font(12.5), if on { BLACK } else { TEXT }, Align2::CENTER_CENTER);
        let rename = |cx: &Cx| cx.rename("Deck name", &deck.name, move |s, v| s.comp.decks[i].name = v);
        // a clip held over a deck opens it, so it can be dropped there
        let over = res.contains_pointer() && egui::DragAndDrop::has_payload_of_type::<Drag>(ui.ctx());
        if (res.clicked() || over) && !on {
            cx.state(move |s, st| {
                s.comp.deck = i;
                st.multi.clear();
            });
        }
        if res.double_clicked() {
            rename(cx);
        }
        res.context_menu(|ui| {
            if cx.item(ui, "Rename…") {
                rename(cx);
            }
            if cx.item(ui, "Duplicate") {
                cx.edit(move |s| M::duplicate_deck(&mut s.comp, i));
            }
            if cx.item_as(ui, "Delete deck", "", false, comp.decks.len() > 1) {
                cx.edit(move |s| M::remove_deck(&mut s.comp, &mut s.rt, i));
            }
        });
    }
    if cx.button(ui, "deck:add", at(x, 28.0), Face::Text("+"), Look { fg: DIM, ..Look::new(6.0).bg(BG) }, "New deck") {
        cx.edit(|s| M::add_deck(&mut s.comp));
    }
    let s = at(r.width() - snap, snap);
    fill(ui, s, PANEL2);
    label(ui, rect(s.left(), s.top(), 74.0, s.height()), "Beat Snap", font(12.0), DIM, Align2::RIGHT_CENTER);
    let snaps: Vec<&'static str> = K::BEAT_SNAPS.iter().map(|b| b.0).collect();
    cx.choice(ui, "comp:beatsnap", rect(s.left() + 78.0, s.top() + 3.0, 106.0, 20.0), &snaps, &comp.beat_snap, 12.0, "Clips wait for the next beat, bar or phrase before they start", |s, v| s.comp.beat_snap = v);
}

/// One quarter lights per beat, clockwise from the top left; outlined every 16 beats.
fn dial(ui: &Ui, m: egui::Pos2, k: f32, beat: f64) {
    let on = beat.floor().rem_euclid(4.0) as usize;
    for i in 0..4 {
        let points = std::iter::once(m).chain((0..=8).map(|j| {
            let a = -std::f32::consts::PI + (i as f32 + j as f32 / 8.0) * std::f32::consts::FRAC_PI_2;
            m + vec2(a.cos(), a.sin()) * k
        }));
        ui.painter().add(Shape::convex_polygon(points.collect(), if i == on { accent() } else { HOVER }, Stroke::NONE));
    }
    if beat.floor() % 16.0 == 0.0 && beat.fract() < 0.5 {
        ui.painter().circle_stroke(m, k + 1.5, Stroke::new(1.0, accent()));
    }
}

pub fn tempo_bar(ui: &mut Ui, cx: &Cx, r: Rect) {
    fill(ui, r, PANEL);
    let (comp, rt) = (&cx.s.comp, &cx.s.rt);
    let range = cx.s.settings.nudge_range;
    dial(ui, pos2(r.left() + 24.0, r.center().y), 12.0, rt.beat);
    let mut x = r.left() + 47.0;
    let mut next = |w: f32| {
        let at = rect(x, r.top() + 5.0, w, r.height() - 10.0);
        x += w + 1.0;
        at
    };
    let look = Look::new(5.0).bg(PANEL);
    let bpm = |cx: &Cx, f: fn(f64) -> f64| cx.act(move |s| s.comp.tempo.bpm = M::clamp_bpm(f(s.comp.tempo.bpm)));
    if cx.button(ui, "tempo:play", next(40.0), Face::Forward, look.on(!rt.paused, accent()), "Run the beat clock") {
        cx.act(|s| s.rt.paused = false);
    }
    if cx.button(ui, "tempo:pause", next(40.0), Face::Pause, look.on(rt.paused, accent()), "Pause the beat clock") {
        cx.act(|s| s.rt.paused = !s.rt.paused);
    }
    if cx.button(ui, "tempo:stop", next(40.0), Face::Stop, look, "Stop: pause and go back to the first beat") {
        cx.act(|s| (s.rt.paused, s.rt.beat) = (true, 0.0));
    }
    label(ui, next(44.0), "BPM", font(12.0), TEXT, Align2::RIGHT_CENTER);
    let field = next(66.0);
    cx.field(ui, "tempo:bpm", field, comp.tempo.bpm, &format!("{:.2}", M::effective_bpm(comp, rt, range)), medium(13.5), PANEL, "Click to type a tempo", |s, v| s.comp.tempo.bpm = M::clamp_bpm(v));
    if cx.button(ui, "tempo:minus", next(34.0), Face::Text("−"), look, "Lower the BPM") {
        bpm(cx, |b| b - K::BPM_STEP);
    }
    if cx.button(ui, "tempo:plus", next(34.0), Face::Text("+"), look, "Raise the BPM") {
        bpm(cx, |b| b + K::BPM_STEP);
    }
    for (name, face, v, tip) in [("tempo:pull", Face::Pull, -1.0, "Slower while held"), ("tempo:push", Face::Push, 1.0, "Faster while held")] {
        let res = cx.button_response(ui, name, next(40.0), face, look, tip);
        if pressed(ui, &res) {
            cx.act(move |s| s.rt.nudge = v);
            cx.on_release(|s| s.rt.nudge = 0.0);
        }
    }
    if cx.button(ui, "tempo:half", next(38.0), Face::Text("/2"), look, "Half the BPM") {
        bpm(cx, |b| b / 2.0);
    }
    if cx.button(ui, "tempo:double", next(38.0), Face::Text("×2"), look, "Double the BPM") {
        bpm(cx, |b| b * 2.0);
    }
    let tap = cx.button_response(ui, "tempo:tap", next(46.0), Face::Text("TAP"), look, "Tap along to the music to set the BPM: at least 2 times, 4 or more is better.");
    if pressed(ui, &tap) {
        let now = ui.input(|i| i.time);
        cx.act(move |s| M::tap(&mut s.comp, &mut s.rt, now));
    }
    if cx.button(ui, "tempo:resync", next(70.0), Face::Text("RESYNC"), look, "Back to the first beat of the first bar") {
        cx.act(|s| s.rt.beat = 0.0);
    }
    // phrase.bar.beat: 4 beats a bar, 8 bars a phrase
    let b = rt.beat.floor();
    let count = format!("{}.{}.{}", (b / K::BEATS_PER_PHRASE).floor() + 1.0, (b / K::BEATS_PER_BAR).floor() % 8.0 + 1.0, b % K::BEATS_PER_BAR + 1.0);
    label(ui, next(60.0), &count, font(12.5), DIM, Align2::CENTER_CENTER);
    for (name, face, redo, any) in [("undo", Face::Undo, false, !cx.st.undo.is_empty()), ("redo", Face::Redo, true, !cx.st.redo.is_empty())] {
        let look = Look { fg: if any { TEXT } else { FAINT }, ..look };
        if cx.button(ui, name, next(36.0), face, look, if redo { "Redo" } else { "Undo" }) {
            cx.state(move |s, st| st.undo(s, redo));
        }
    }
    for (i, (name, face, dir, tip)) in [("dir:back", Face::Back, -1, "Play all clips backward"), ("dir:pause", Face::Pause, 0, "Pause all clips"), ("dir:forward", Face::Forward, 1, "Play all clips forward")].into_iter().enumerate() {
        if cx.button(ui, name, rect(r.right() - 126.0 + i as f32 * 41.0, r.top() + 5.0, 40.0, r.height() - 10.0), face, look, tip) {
            cx.act(move |s| s.set_directions(dir));
        }
    }
}
