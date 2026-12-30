//! The rows panels are made of: a label with a number, a choice, a text or buttons. Every row takes what it shows
//! and what a change does; undo, animation, reset and dragging to a dial come with it.
use super::*;
use crate::rules::types::Effect;
use egui::{pos2, vec2, Align2, Color32, Id, Response, Sense};

pub const LINE: f32 = 23.0;

/// A number: its name, key (see `Animated`), range and resting value.
#[derive(Clone, Copy)]
pub struct Num<'t> {
    label: &'t str,
    key: &'t str,
    pub min: f64,
    pub max: f64,
    rest: f64,
    step: f64,
    /// It is shown times this, with so many digits and this behind it.
    unit: f64,
    digits: Option<usize>,
    after: &'t str,
    moves: bool,
    tip: &'t str,
}

/// A number that can be animated.
pub fn num<'t>(label: &'t str, key: &'t str, min: f64, max: f64, rest: f64) -> Num<'t> {
    Num { label, key, min, max, rest, step: 0.0, unit: 1.0, digits: None, after: "", moves: true, tip: "" }
}

impl<'t> Num<'t> {
    pub fn step(self, step: f64) -> Self {
        Num { step, ..self }
    }
    pub fn shown(self, unit: f64, digits: usize, after: &'t str) -> Self {
        Num { unit, digits: Some(digits), after, ..self }
    }
    /// It can't be animated.
    pub fn still(self) -> Self {
        Num { moves: false, ..self }
    }
    pub fn tip(self, tip: &'t str) -> Self {
        Num { tip, ..self }
    }
    fn write(&self, v: f64) -> String {
        let v = v * self.unit;
        format!("{v:.*}{}", self.digits.unwrap_or(if v.abs() >= 100.0 { 0 } else { 2 }), self.after)
    }
    /// Whole steps, and not outside the range.
    fn fit(&self) -> impl Fn(f64) -> f64 + Clone + 'static {
        let (min, max, step) = (self.min, self.max, self.step);
        move |v| if step > 0.0 { (v / step).round() * step } else { v }.clamp(min, max)
    }
}

/// A parameter: what is animated, or dragged to a dial.
#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub of: Of,
    pub fx: Option<String>,
    pub key: String,
    pub label: String,
    pub min: f64,
    pub max: f64,
    pub unit: f64,
}

pub struct Rows<'a, 'c, 's> {
    pub cx: &'a Cx<'s>,
    pub ui: &'c mut Ui,
    pub of: Of,
    /// The effect the rows are about.
    pub fx: Option<String>,
    /// The name of the panel and the part of it, for the names of what can be clicked.
    pub scope: String,
    pub part: String,
    pub hide: bool,
}

/// Seconds as hours, minutes and seconds.
pub fn clock(s: f64) -> String {
    format!("{:02}:{:02}:{:02}", (s / 3600.0) as u64, (s / 60.0) as u64 % 60, s as u64 % 60)
}

pub fn text_width(ui: &Ui, text: &str, size: f32) -> f32 {
    ui.painter().layout_no_wrap(text.into(), medium(size), TEXT).size().x
}

/// Cut a piece off the left.
pub fn cut_left(r: &mut Rect, w: f32) -> Rect {
    let piece = rect(r.left(), r.top(), w.min(r.width()), r.height());
    r.min.x += w + 2.0;
    piece
}

/// Cut a piece off the right.
pub fn cut_right(r: &mut Rect, w: f32) -> Rect {
    let piece = Rect::from_min_max(pos2(r.right() - w, r.top()), r.max);
    r.max.x -= w + 2.0;
    piece
}

impl<'a, 'c, 's> Rows<'a, 'c, 's> {
    pub fn new(cx: &'a Cx<'s>, ui: &'c mut Ui, of: Of, scope: &str) -> Self {
        Rows { cx, ui, of, fx: None, scope: scope.into(), part: String::new(), hide: false }
    }

    pub fn name(&self, what: &str) -> String {
        format!("{}:{}:{what}", self.scope, self.part)
    }

    /// Change the owner of these rows.
    pub fn on<T: Part, A: 'static>(&self, f: impl FnOnce(&mut T, A) + 'static) -> impl FnOnce(&mut Session, A) + 'static {
        let id = self.of.id().to_string();
        move |s, v| {
            if let Some(t) = T::find(&mut s.comp, &id) {
                f(t, v);
            }
        }
    }

    /// Change the effect of these rows.
    pub fn on_fx<A: 'static>(&self, f: impl FnOnce(&mut Effect, A) + 'static) -> impl FnOnce(&mut Session, A) + 'static {
        let (of, fx) = (self.of.clone(), self.fx.clone().unwrap_or_default());
        move |s, v| {
            if let Some(e) = of.effects_mut(&mut s.comp).and_then(|l| l.iter_mut().find(|e| e.id == fx)) {
                f(e, v);
            }
        }
    }

    pub fn edit<T: Part>(&self, f: impl FnOnce(&mut T) + 'static) {
        let set = self.on(move |t: &mut T, ()| f(t));
        self.cx.edit(move |s| set(s, ()));
    }

    /// Room for a line, None when it is folded away.
    pub fn room(&mut self, h: f32) -> Option<Rect> {
        (!self.hide).then(|| {
            let (r, _) = self.ui.allocate_exact_size(vec2(self.ui.available_width(), h), Sense::hover());
            Rect::from_min_max(r.min, pos2(r.right() - 8.0, r.bottom()))
        })
    }

    fn split(&self, r: Rect) -> (Rect, Rect) {
        let w = (r.width() * 0.34).min(116.0);
        (rect(r.left(), r.top(), w, LINE - 2.0), Rect::from_min_max(pos2(r.left() + w + 2.0, r.top()), pos2(r.right(), r.bottom() - 2.0)))
    }

    /// A line with its label; the rest of the line is for the caller.
    pub fn line(&mut self, name: &str, h: f32) -> Option<Rect> {
        let r = self.room(h)?;
        let (l, rest) = self.split(r);
        label(self.ui, l, name, font(12.0), mix(PANEL, TEXT, 0.85), Align2::RIGHT_CENTER);
        Some(rest)
    }

    /// The head of a part, folded by a click. What is returned is the room for buttons at its right.
    pub fn section(&mut self, title: &str, part: &str) -> Rect {
        self.hide = false;
        self.part = part.into();
        self.ui.add_space(3.0);
        let r = self.room(24.0).expect("a head is never hidden");
        let folded = self.cx.st.folded.contains(part);
        let res = self.cx.area(self.ui, &self.name("fold"), r, Sense::click());
        fill(self.ui, r.expand2(vec2(8.0, 0.0)), PANEL2);
        sign(self.ui, rect(r.left(), r.top(), 18.0, r.height()), if folded { Face::Forward } else { Face::Down }, 3.2, DIM);
        label(self.ui, Rect::from_min_max(pos2(r.left() + 16.0, r.top()), r.max), title, medium(12.0), TEXT, Align2::LEFT_CENTER);
        if res.clicked() {
            let part = part.to_string();
            self.cx.state(move |_, st| {
                if !st.folded.remove(&part) {
                    st.folded.insert(part);
                }
            });
        }
        self.hide = folded;
        Rect::from_min_max(pos2(r.left() + 90.0, r.top() + 2.0), pos2(r.right(), r.bottom() - 2.0))
    }

    /// A button at the right end of `r`.
    pub fn end_button(&self, r: &mut Rect, text: &str, tip: &str) -> bool {
        let at = cut_right(r, text_width(self.ui, text, 11.5) + 14.0);
        self.cx.button(self.ui, &self.name(text), at, Face::Text(text), Look::new(4.8), tip)
    }

    /// Buttons in a row: which one was clicked. The lit ones say what is on.
    pub fn buttons(&mut self, name: &str, list: &[(Face, &str, bool)], tip: &str) -> Option<usize> {
        let mut r = self.line(name, LINE)?;
        let mut hit = None;
        for (i, (face, what, on)) in list.iter().enumerate() {
            let w = if let Face::Text(t) = face { text_width(self.ui, t, 11.5) + 14.0 } else { 28.0 };
            let at = cut_left(&mut r, w);
            if self.cx.button(self.ui, &self.name(&format!("{name}={what}")), at, *face, Look::new(4.8).on(*on, accent()), tip) {
                hit = Some(i);
            }
        }
        hit
    }

    /// One of a few words.
    pub fn seg(&mut self, name: &str, list: &[&str], now: usize, tip: &str, set: impl FnOnce(&mut Session, usize) + 'static) {
        let list: Vec<_> = list.iter().enumerate().map(|(i, t)| (Face::Text(t), *t, i == now)).collect();
        if let Some(i) = self.buttons(name, &list, tip) {
            self.cx.edit(move |s| set(s, i));
        }
    }

    pub fn pick(&mut self, name: &str, list: &[&str], now: &str, tip: &str, set: impl FnOnce(&mut Session, String) + 'static) {
        if let Some(r) = self.line(name, LINE) {
            self.cx.choice(self.ui, &self.name(name), r, list, now, 12.0, tip, set);
        }
    }

    /// A choice where two things can have the same name: `set` gets the number.
    pub fn pick_nth(&mut self, name: &str, list: &[&str], now: usize, tip: &str, set: impl FnOnce(&mut Session, usize) + 'static) {
        if let Some(r) = self.line(name, LINE) {
            if let Some(i) = self.cx.choose(self.ui, &self.name(name), r, list, list.get(now).unwrap_or(&""), 12.0, tip) {
                self.cx.edit(move |s| set(s, i));
            }
        }
    }

    pub fn check(&mut self, name: &str, text: &str, on: bool, set: impl FnOnce(&mut Session, bool) + 'static) {
        let Some(r) = self.line(name, LINE) else { return };
        let res = self.cx.area(self.ui, &self.name(name), r, Sense::click());
        let b = rect(r.left() + 2.0, r.center().y - 7.0, 14.0, 14.0);
        fill(self.ui, b, if on { accent() } else { INSET });
        frame(self.ui, b, 1.0, if on { accent() } else if res.hovered() { DIM } else { FAINT });
        if on {
            let m = b.center();
            self.ui.painter().line(vec![m + vec2(-3.5, 0.0), m + vec2(-1.0, 3.0), m + vec2(4.0, -3.5)], egui::Stroke::new(1.8, BLACK));
        }
        label(self.ui, Rect::from_min_max(pos2(b.right() + 1.0, r.top()), r.max), text, font(11.5), DIM, Align2::LEFT_CENTER);
        if res.clicked() {
            self.cx.edit(move |s| set(s, !on));
        }
    }

    /// Text that is changed while it is typed. One visit to the field is one step to undo.
    pub fn text(&mut self, name: &str, now: &str, lines: usize, set: impl FnOnce(&mut Session, String) + 'static) {
        let Some(r) = self.line(name, if lines > 1 { 12.0 + lines as f32 * 15.0 } else { LINE }) else { return };
        let full = self.name(name);
        let id = Id::unique((&full, "text"));
        self.cx.targets.borrow_mut().insert(full, r.intersect(self.ui.clip_rect()));
        let mut text = now.to_string();
        let edit = if lines > 1 { egui::TextEdit::multiline(&mut text).desired_rows(lines) } else { egui::TextEdit::singleline(&mut text) };
        let res = inside(self.ui, r, |ui| ui.add_sized(r.size(), edit.id(id).margin(vec2(5.0, 3.0))));
        if res.gained_focus() {
            self.ui.data_mut(|d| d.insert_temp(id, false));
        }
        if res.changed() {
            if self.ui.data_mut(|d| std::mem::replace(d.get_temp_mut_or(id, false), true)) {
                self.cx.act(move |s| set(s, text));
            } else {
                self.cx.edit(move |s| set(s, text));
            }
        }
    }

    pub fn info(&mut self, name: &str, text: &str, col: Color32) {
        if let Some(r) = self.line(name, LINE - 2.0) {
            label(self.ui, r, text, font(12.0), col, Align2::LEFT_CENTER);
        }
    }

    /// A remark, over as many lines as it needs.
    pub fn hint(&mut self, text: &str, col: Color32) {
        if self.hide {
            return;
        }
        let g = self.ui.painter().layout(text.into(), font(11.5), col, (self.ui.available_width() - 24.0).max(60.0));
        if let Some(r) = self.room(g.size().y + 8.0) {
            self.ui.painter().galley(r.min + vec2(10.0, 4.0), g, col);
        }
    }

    pub fn colour(&mut self, name: &str, now: &str, set: impl FnOnce(&mut Session, String) + 'static) {
        let Some(mut r) = self.line(name, LINE) else { return };
        let c = hex(now).unwrap_or(Color32::WHITE);
        let mut rgb = [c.r(), c.g(), c.b()];
        let res = inside(self.ui, cut_left(&mut r, 48.0), |ui| ui.push_id((self.scope.as_str(), self.part.as_str(), name), |ui| ui.color_edit_button_srgb(&mut rgb)).inner);
        label(self.ui, r, now, font(11.5), DIM, Align2::LEFT_CENTER);
        if res.changed() {
            let v = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
            if self.ui.input(|i| i.pointer.primary_pressed()) {
                self.cx.edit(move |s| set(s, v));
            } else {
                self.cx.act(move |s| set(s, v));
            }
        }
    }

    /// Two whole numbers: a width and a height.
    pub fn pair(&mut self, name: &str, (w, h): (f64, f64), (min, max): (f64, f64), note: &str, set: impl Fn(&mut Session, usize, f64) + Clone + 'static) {
        let Some(mut r) = self.line(name, LINE) else { return };
        for (i, (v, what)) in [(w, "width"), (h, "height")].into_iter().enumerate() {
            let set = set.clone();
            self.cx.field(self.ui, &self.name(&format!("{name}={what}")), cut_left(&mut r, 52.0), v, &format!("{v}"), font(12.0), INSET, "Click to type", move |s, v| set(s, i, v.round().clamp(min, max)));
            if i == 0 {
                label(self.ui, cut_left(&mut r, 12.0), "×", font(12.0), DIM, Align2::CENTER_CENTER);
            }
        }
        label(self.ui, r, note, font(11.5), DIM, Align2::LEFT_CENTER);
    }

    /// A number of the owner, or of the effect, by its key.
    pub fn number(&mut self, n: Num, value: f64) {
        let (of, fx, key) = (self.of.clone(), self.fx.clone(), n.key.to_string());
        self.number_with(n, value, move |s, v| of.set(&mut s.comp, fx.as_deref(), &key, v));
    }

    /// Label, value, − and +, fader, and the button that animates it. What is returned is where the row is, and its label.
    pub fn number_with(&mut self, n: Num, value: f64, set: impl Fn(&mut Session, f64) + Clone + 'static) -> Option<(Rect, Response)> {
        let whole = self.room(LINE)?;
        let (l, mut r) = self.split(whole);
        let (cx, name) = (self.cx, self.name(n.label));
        let param = || Param { of: self.of.clone(), fx: self.fx.clone(), key: n.key.into(), label: n.label.into(), min: n.min, max: n.max, unit: n.unit };
        let id = self.fx.as_deref().unwrap_or(self.of.id());
        let animated = n.moves && self.of.anims(&cx.s.comp, self.fx.as_deref()).is_some_and(|a| a.contains_key(n.key));
        let shown = if n.moves { cx.now(id, n.key, value) } else { value };
        let fit = n.fit();
        let set = move |s: &mut Session, v: f64| set(s, fit(v));

        let lab = cx.area(self.ui, &format!("{name}:label"), l, if n.moves { Sense::click_and_drag() } else { Sense::click() });
        label(self.ui, l, n.label, font(12.0), if n.moves && lab.hovered() { accent() } else { mix(PANEL, TEXT, 0.85) }, Align2::RIGHT_CENTER);
        if n.moves && lab.drag_started() {
            lab.dnd_set_drag_payload(param());
        }
        let unit = n.unit;
        let val = cx.field(self.ui, &format!("{name}:value"), cut_left(&mut r, 50.0), shown * unit, &n.write(shown), font(11.5), INSET, "Click to type", {
            let set = set.clone();
            move |s, v| set(s, v / unit)
        });
        let step = if n.step >= 1.0 { n.step } else { (n.max - n.min) / 100.0 };
        for (sign, by) in [("−", -step), ("+", step)] {
            let mut at = cut_left(&mut r, 15.0);
            at.max.x += 1.0;
            if cx.button(self.ui, &format!("{name}:{sign}"), at, Face::Text(sign), Look::new(5.2).bg(PANEL), "") {
                let set = set.clone();
                cx.edit(move |s| set(s, value + by));
            }
        }
        if n.moves {
            let look = Look { fg: DIM, ..Look::new(4.2) };
            if cx.button(self.ui, &format!("{name}:animate"), cut_right(&mut r, 20.0), Face::Wave, look.on(animated, accent()), "Animate this: by time, tempo, clip position, sound or a dashboard dial") {
                anim::open(cx, param());
            }
        } else {
            cut_right(&mut r, 20.0);
        }
        let fader = cx.fader(self.ui, &name, r.shrink2(vec2(1.0, 2.0)), shown, Fader { min: n.min, max: n.max, rest: n.rest, ..ACROSS }, n.tip, set.clone());
        lab.union(val).union(fader).context_menu(|ui| {
            if cx.item(ui, &format!("Reset {}", n.label)) {
                let rest = n.rest;
                cx.edit(move |s| set(s, rest));
            }
            if n.moves && cx.item(ui, "Animate…") {
                anim::open(cx, param());
            }
        });
        Some((whole, lab))
    }
}
