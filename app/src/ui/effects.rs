//! The effects of the composition, a group, a layer or a clip.
use super::rows::*;
use super::*;
use crate::rules::constants as K;
use crate::rules::types::{AudioEffect, Effect};
use egui::{pos2, vec2, Align2, Sense};

/// Dragged from the list of effects.
#[derive(Clone, Copy)]
pub struct NewEffect(pub &'static str);

/// An effect on its way to another place in its list.
pub struct MoveEffect {
    of: Of,
    from: usize,
    pub name: String,
}

const HUES: [f32; 8] = [0.0, 0.08, 0.16, 0.33, 0.5, 0.6, 0.75, 0.9];

/// A bright colour by its hue, 0..1.
pub fn hue(h: f32) -> egui::Color32 {
    egui::ecolor::Hsva::new(h, 1.0, 1.0, 1.0).into()
}

/// A new effect, with the values of its preset called Default when there is one.
fn fresh(s: &Session, kind: &str) -> Effect {
    let mut e = Effect::new(kind);
    if let Some(d) = s.settings.fx_presets.get(kind).and_then(|p| p.get("Default")) {
        e.values.iter_mut().zip(d).for_each(|(v, d)| *v = *d);
    }
    e
}

pub fn add(cx: &Cx, of: &Of, kind: &'static str) {
    let of = of.clone();
    cx.state(move |s, st| {
        st.remember(s);
        let e = fresh(s, kind);
        if let Some(l) = of.effects_mut(&mut s.comp) {
            l.push(e);
            s.status = format!("Added {kind}.");
        }
    });
}

/// An effect dropped on `r` goes to `of`.
pub fn take(ui: &Ui, cx: &Cx, r: Rect, of: &Of) {
    if let Some(e) = dropped::<NewEffect>(ui, r, |_| true) {
        add(cx, of, e.0);
    }
}

fn preset_menu(ui: &mut Ui, cx: &Cx, kind: &str, now: &[f64], original: Vec<f64>, set: impl FnOnce(&mut Session, Vec<f64>) + 'static) {
    let mine = cx.s.settings.fx_presets.get(kind);
    let mut picked = None;
    cx.menu_head(ui, &format!("{kind} presets"));
    for (name, v) in mine.into_iter().flatten() {
        if cx.item(ui, name) {
            picked = Some(v.clone());
        }
    }
    if mine.is_some() {
        cx.menu_line(ui);
    }
    let save = |kind: String, now: Vec<f64>| move |s: &mut Session, _: &mut State, name: String| done(s.settings.fx_presets.entry(kind).or_default().insert(name, now));
    if cx.item(ui, "Save preset…") {
        cx.ask("Preset name", "My preset", save(kind.into(), now.to_vec()));
    }
    if cx.item(ui, "Save as default") {
        let save = save(kind.into(), now.to_vec());
        cx.state(move |s, st| save(s, st, "Default".into()));
    }
    if cx.item(ui, "Reset to original values") {
        picked = Some(original);
    }
    if let Some(mine) = mine {
        cx.submenu(ui, "Remove a preset", |ui| {
            for name in mine.keys() {
                if cx.item_as(ui, name, "", false, true) {
                    let (kind, name) = (kind.to_string(), name.clone());
                    cx.act(move |s| {
                        if let Some(p) = s.settings.fx_presets.get_mut(&kind) {
                            p.remove(&name);
                            if p.is_empty() {
                                s.settings.fx_presets.remove(&kind);
                            }
                        }
                    });
                }
            }
        });
    }
    if let Some(v) = picked {
        cx.edit(move |s| set(s, v));
    }
}

/// The list of effects with everything that can be set.
pub fn list(p: &mut Rows, title: &str) {
    let (cx, of) = (p.cx, p.of.clone());
    let mut r = p.section(title, "Effects");
    let mut names: Vec<&'static str> = K::EFFECTS.iter().map(|e| e.0).collect();
    names.sort_unstable();
    if let Some(i) = cx.choose(p.ui, &p.name("add"), cut_right(&mut r, 104.0), &names, "Add effect…", 11.5, "") {
        add(cx, &of, names[i]);
    }
    let effects = of.effects(&cx.s.comp);
    for (i, e) in effects.iter().enumerate() {
        effect(p, e, i, effects.len());
    }
    if let Some(r) = p.room(30.0) {
        let r = r.shrink2(vec2(6.0, 4.0));
        frame(p.ui, r, 1.0, CELL);
        label(p.ui, r, "Drop effects here", font(11.5), FAINT, Align2::CENTER_CENTER);
    }
}

fn effect(p: &mut Rows, e: &Effect, i: usize, count: usize) {
    let (cx, of) = (p.cx, p.of.clone());
    let Some(head) = p.room(25.0) else { return };
    let top = head.top();
    let part = std::mem::replace(&mut p.part, format!("Effects:{i}"));
    p.fx = Some(e.id.clone());
    let params = K::effect(&e.kind).unwrap_or_default();
    let folded = e.extra.get("folded").and_then(serde_json::Value::as_bool).unwrap_or(false);

    let mut r = Rect::from_min_max(pos2(head.left() + 6.0, head.top() + 2.0), pos2(head.right(), head.bottom() - 1.0));
    let mut end = |w| {
        let mut at = cut_right(&mut r, w);
        at.max.x += 1.0;
        at
    };
    let look = Look::new(4.2);
    if cx.button(p.ui, &p.name("remove"), end(22.0), Face::Cross, look.eject(), "Remove the effect") {
        let of = of.clone();
        cx.edit(move |s| done(of.effects_mut(&mut s.comp).map(|l| l.remove(i))));
    }
    if cx.button(p.ui, &p.name("bypass"), end(22.0), Face::Text("B"), Look::new(4.8).on(e.bypass, RED), "Bypass the effect") {
        let set = p.on_fx(|e, ()| e.bypass = !e.bypass);
        cx.edit(move |s| set(s, ()));
    }
    for (face, what, tip, to) in [(Face::Down, "down", "Move down", (i + 1 < count).then_some(i + 1)), (Face::Up, "up", "Move up", i.checked_sub(1))] {
        let look = if to.is_some() { look } else { Look { fg: FAINT, hover: CELL, ..look } };
        if let (true, Some(to)) = (cx.button(p.ui, &p.name(what), end(20.0), face, Look { size: 3.4, ..look }, tip), to) {
            let of = of.clone();
            cx.edit(move |s| done(of.effects_mut(&mut s.comp).map(|l| l.swap(i, to))));
        }
    }
    let menu = cx.button_response(p.ui, &p.name("presets"), end(22.0), Face::Lines, look, "Presets");
    egui::Popup::menu(&menu).show(|ui| {
        let set = p.on_fx(|e, v: Vec<f64>| e.values = v);
        preset_menu(ui, cx, &e.kind, &e.values, params.iter().map(|p| p.1).collect(), set);
    });
    let res = cx.area(p.ui, &p.name("title"), r, Sense::click_and_drag());
    fill(p.ui, r, if res.hovered() { mix(TEAL, HOVER, 0.5) } else { TEAL });
    sign(p.ui, rect(r.left(), r.top(), 18.0, r.height()), if folded { Face::Forward } else { Face::Down }, 3.2, accent());
    label(p.ui, Rect::from_min_max(pos2(r.left() + 15.0, r.top()), r.max), &e.kind, medium(12.0), if e.bypass { DIM } else { TEXT }, Align2::LEFT_CENTER);
    if res.clicked() {
        let set = p.on_fx(move |e, ()| done(e.extra.insert("folded".into(), (!folded).into())));
        cx.act(move |s| set(s, ()));
    }
    if res.drag_started() {
        res.dnd_set_drag_payload(MoveEffect { of: of.clone(), from: i, name: e.kind.clone() });
    }
    res.on_hover_text("Click to fold, drag onto another effect to change the order");

    p.hide = folded;
    p.number(num("Opacity", "mix", 0.0, 1.0, 1.0).tip("How much of the effect is mixed in"), e.mix);
    let set = p.on_fx(|e, v| e.blend = v);
    p.pick("Blend Mode", K::BLENDS, &e.blend, "How the effect lies over the picture before it. Alpha simply replaces it.", set);
    if e.kind == "Text Block" {
        let word = |k: &str, or: &str| e.extra.get(k).and_then(serde_json::Value::as_str).unwrap_or(or).to_string();
        let set = |p: &Rows, k: &'static str| p.on_fx(move |e, v: String| done(e.extra.insert(k.into(), v.into())));
        let f = set(p, "text");
        p.text("Text", &word("text", ""), 3, f);
        let (f, font) = (set(p, "font"), word("font", K::TEXT_FONT_DEFAULT));
        p.pick("Font", &fonts(&font), &font, "", f);
        let f = set(p, "style");
        p.pick("Style", K::TEXT_STYLES, &word("style", "Bold"), "", f);
        let f = set(p, "color");
        p.colour("Color", &word("color", "#ffffff"), f);
        let f = p.on_fx(|e, v: usize| done(e.extra.insert("align".into(), v.into())));
        p.seg("Alignment", K::TEXT_ALIGNS, e.extra.get("align").and_then(serde_json::Value::as_f64).unwrap_or(0.0) as usize, "", f);
    }
    for (vi, (name, rest, min, max)) in params.iter().enumerate() {
        let key = format!("v{vi}");
        p.number(num(name, &key, *min, *max, *rest), e.value(vi));
        if *name == "Hue" {
            if let Some(mut r) = p.line("", 17.0) {
                for h in HUES {
                    let at = cut_left(&mut r, 17.0);
                    fill(p.ui, at, hue(h));
                    if cx.area(p.ui, &p.name(&format!("hue={h}")), at, Sense::click()).clicked() {
                        let (of, id, key) = (of.clone(), e.id.clone(), key.clone());
                        cx.edit(move |s| of.set(&mut s.comp, Some(&id), &key, h.into()));
                    }
                }
            }
        }
    }
    p.hide = false;
    (p.fx, p.part) = (None, part);
    let whole = Rect::from_min_max(pos2(head.left(), top), pos2(head.right(), p.ui.next_widget_position().y));
    if let Some(m) = dropped::<MoveEffect>(p.ui, whole, |m| m.of == of && m.from != i) {
        cx.edit(move |s| {
            if let Some(l) = of.effects_mut(&mut s.comp).filter(|l| m.from < l.len()) {
                let e = l.remove(m.from);
                l.insert(i.min(l.len()), e);
            }
        });
    }
}

/// The fonts to choose from, with the one in use when it isn't among them.
pub fn fonts(now: &str) -> Vec<&str> {
    let other = Some(now).filter(|f| !K::TEXT_FONTS.contains(f));
    other.into_iter().chain(K::TEXT_FONTS.iter().copied()).collect()
}

/// The effects on the sound.
pub fn audio_list(p: &mut Rows, title: &str, effects: &[AudioEffect]) {
    let (cx, of) = (p.cx, p.of.clone());
    let mut r = p.section(title, "Audio effects");
    let names: Vec<&'static str> = K::AUDIO_EFFECTS.iter().map(|e| e.0).collect();
    if let Some(i) = cx.choose(p.ui, &p.name("add"), cut_right(&mut r, 104.0), &names, "Add effect…", 11.5, "") {
        let (of, kind) = (of.clone(), names[i]);
        cx.edit(move |s| done(of.audio_effects_mut(&mut s.comp).map(|l| l.push(AudioEffect::new(kind)))));
    }
    for (i, e) in effects.iter().enumerate() {
        let Some(head) = p.room(25.0) else { return };
        p.part = format!("Audio effects:{i}");
        let on = |of: &Of, f: fn(&mut AudioEffect)| {
            let of = of.clone();
            cx.edit(move |s| done(of.audio_effects_mut(&mut s.comp).and_then(|l| l.get_mut(i)).map(f)));
        };
        let mut r = Rect::from_min_max(pos2(head.left() + 6.0, head.top() + 2.0), pos2(head.right(), head.bottom() - 1.0));
        if cx.button(p.ui, &p.name("remove"), cut_right(&mut r, 21.0), Face::Cross, Look::new(4.2).eject(), "Remove the effect") {
            let of = of.clone();
            cx.edit(move |s| done(of.audio_effects_mut(&mut s.comp).map(|l| l.remove(i))));
        }
        if cx.button(p.ui, &p.name("bypass"), cut_right(&mut r, 21.0), Face::Text("B"), Look::new(4.8).on(e.bypass, RED), "Bypass the effect") {
            on(&of, |e| e.bypass = !e.bypass);
        }
        let params = K::audio_effect(&e.kind).unwrap_or_default();
        let menu = cx.button_response(p.ui, &p.name("presets"), cut_right(&mut r, 21.0), Face::Lines, Look::new(4.2), "Presets");
        egui::Popup::menu(&menu).show(|ui| {
            let of = of.clone();
            preset_menu(ui, cx, &e.kind, &e.values, params.iter().map(|p| p.1).collect(), move |s, v| done(of.audio_effects_mut(&mut s.comp).and_then(|l| l.get_mut(i)).map(|e| e.values = v)));
        });
        fill(p.ui, r, mix(PANEL2, AUDIO, 0.6));
        label(p.ui, r, &e.kind, medium(12.0), if e.bypass { DIM } else { TEXT }, Align2::LEFT_CENTER);
        for (vi, (name, rest, min, max)) in params.iter().enumerate() {
            let of = of.clone();
            p.number_with(num(name, "", *min, *max, *rest).still(), e.values.get(vi).copied().unwrap_or(*rest), move |s, v| {
                if let Some(e) = of.audio_effects_mut(&mut s.comp).and_then(|l| l.get_mut(i)) {
                    e.values.resize(e.values.len().max(vi + 1), 0.0);
                    e.values[vi] = v;
                }
            });
        }
    }
}
