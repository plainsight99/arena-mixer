//! Advanced Output: which part of the picture goes where on which projector, and lights over the picture.
use super::panels::{scroll, tab};
use super::rows::*;
use super::*;
use crate::compose::View;
use crate::rules::dmx::{new_fixture, FixtureType, COLOR_SPACES, DISTRIBUTIONS};
use crate::rules::output::{open_screens, point_in_poly, Mask, Pt, Screen, Slice, SliceSource, Warp};
use crate::rules::{resolume, uid};
use egui::{pos2, vec2, Align2, Color32, Pos2, Sense, Stroke};
use std::path::PathBuf;

/// The shaders take no more points for a polygon or a mask.
const POINTS: usize = 16;
const YELLOW: Color32 = Color32::from_rgb(255, 210, 74);
const MASK: Color32 = Color32::from_rgb(255, 107, 107);
const FOLDER: &str = "AdvancedOutput";

/// What the editor remembers.
#[derive(Default)]
pub struct Adv {
    /// Input Selection is open, not Output Transformation.
    input: bool,
    screen: usize,
    slice: Option<usize>,
    mask: Option<usize>,
    /// Several slices, in the order they were picked: the first is the one the others follow.
    multi: Vec<usize>,
    fixture: Option<usize>,
    /// The kind of light in the fixture editor.
    kind: usize,
    guides: bool,
    undo: Vec<Vec<Screen>>,
    redo: Vec<Vec<Screen>>,
    grab: Option<Grab>,
    /// The setup as it is on the disk, and as it was a moment ago.
    pub kept: Vec<Screen>,
    pub changed: Vec<Screen>,
}

/// Something held with the mouse. Where it goes is worked out from where it was, so nothing adds up.
struct Grab {
    what: What,
    from: Pt,
    was: Screen,
    moved: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    /// A corner of the slice.
    Corner(usize),
    /// A point of the mask, the polygon or the warp grid.
    Point(usize),
    Whole,
    Fixture,
    Resize,
}

#[derive(Clone, Copy, PartialEq)]
enum Set {
    Mask,
    Poly,
    Warp,
}

impl Adv {
    pub fn remember(&mut self, screens: &[Screen]) {
        self.undo.push(screens.to_vec());
        if self.undo.len() > UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    #[cfg(test)]
    pub fn undo_steps(&self) -> usize {
        self.undo.len()
    }

    fn pick(&mut self, screen: usize, slice: Option<usize>, mask: Option<usize>) {
        (self.screen, self.slice, self.mask) = (screen, slice, mask);
        self.multi.clear();
        self.fixture = None;
    }

    /// The slices that are selected.
    fn picked(&self) -> Vec<usize> {
        if self.multi.is_empty() { self.slice.into_iter().collect() } else { self.multi.clone() }
    }

    /// What the engine draws for the editor.
    pub fn view(&self, screens: &[Screen]) -> View {
        let lights = screens.get(self.screen).is_some_and(|s| s.kind == "DMX");
        View { screen: self.screen, slice: self.slice.filter(|_| !lights), input: self.input || lights }
    }

    /// The points that can be dragged one by one, in the units of the picture.
    fn points(&self, s: &Screen, input: bool) -> Option<(Set, Vec<Pt>)> {
        let sl = self.slice.and_then(|k| s.slices.get(k));
        match (input, self.mask.and_then(|k| s.masks.get(k))) {
            (false, Some(m)) => Some((Set::Mask, m.points.clone())),
            (false, None) => Some((Set::Warp, sl?.warp.as_ref()?.points.clone())),
            (true, _) => {
                let sl = sl?;
                Some((Set::Poly, sl.poly.as_ref()?.iter().map(|p| inside_out(sl, *p)).collect()))
            }
        }
    }

    /// What is under the mouse, and what is selected with it.
    fn hit(&self, s: &Screen, input: bool, p: Pt, near: f64) -> Option<(What, Option<usize>)> {
        let close = |q: &Pt| (q[0] - p[0]).abs() < near && (q[1] - p[1]).abs() < near;
        if s.kind == "DMX" {
            if self.fixture.and_then(|k| s.fixtures.get(k)).is_some_and(|f| close(&[f.x + f.w, f.y + f.h])) {
                return Some((What::Resize, self.fixture));
            }
            let over = |f: &crate::rules::output::Fixture| (f.x..=f.x + f.w).contains(&p[0]) && (f.y..=f.y + f.h).contains(&p[1]);
            return s.fixtures.iter().rposition(over).map(|k| (What::Fixture, Some(k)));
        }
        if let Some(i) = self.points(s, input).and_then(|(_, list)| list.iter().position(close)) {
            return Some((What::Point(i), self.slice));
        }
        let mask = self.mask.filter(|_| !input).and_then(|k| s.masks.get(k));
        if let Some(sl) = self.slice.and_then(|k| s.slices.get(k)).filter(|sl| mask.is_none() && (input || sl.warp.is_none())) {
            let corners = if input { quad(sl.input) } else { sl.corners };
            if let Some(i) = corners.iter().position(close) {
                return Some((What::Corner(i), self.slice));
            }
        }
        if mask.is_some_and(|m| point_in_poly(p[0], p[1], &m.points)) {
            return Some((What::Whole, self.slice));
        }
        s.slices.iter().rposition(|sl| point_in_poly(p[0], p[1], &shape(sl, input))).map(|k| (What::Whole, Some(k)))
    }

    /// The screen after something of it was dragged by `d`.
    fn dragged(&self, was: &Screen, what: What, input: bool, d: Pt) -> Screen {
        let mut s = was.clone();
        let add = |p: &mut Pt| *p = [p[0] + d[0], p[1] + d[1]];
        let mask = self.mask.filter(|_| !input).and_then(|k| s.masks.get_mut(k));
        let Some(f) = self.fixture.and_then(|k| s.fixtures.get_mut(k)) else {
            let Some(sl) = self.slice.and_then(|k| s.slices.get_mut(k)) else {
                match (what, mask) {
                    (What::Point(i), Some(m)) => add(&mut m.points[i]),
                    (_, Some(m)) => m.points.iter_mut().for_each(add),
                    _ => {}
                }
                return s;
            };
            match (what, mask) {
                (What::Point(i), Some(m)) => add(&mut m.points[i]),
                (_, Some(m)) => m.points.iter_mut().for_each(add),
                (What::Point(i), None) if input => {
                    let [_, _, w, h] = sl.input;
                    if let Some(q) = sl.poly.as_mut().map(|q| &mut q[i]) {
                        *q = [(q[0] + d[0] / w).clamp(0.0, 1.0), (q[1] + d[1] / h).clamp(0.0, 1.0)];
                    }
                }
                (What::Point(i), None) => done(sl.warp.as_mut().map(|w| add(&mut w.points[i]))),
                (What::Corner(i), None) if input => {
                    let [x, y, w, h] = sl.input;
                    let (left, top) = (i == 0 || i == 3, i < 2);
                    let (dx, dy) = (if left { d[0].min(w - 8.0) } else { d[0].max(8.0 - w) }, if top { d[1].min(h - 8.0) } else { d[1].max(8.0 - h) });
                    sl.input = [if left { x + dx } else { x }, if top { y + dy } else { y }, if left { w - dx } else { w + dx }, if top { h - dy } else { h + dy }];
                }
                (What::Corner(i), None) => add(&mut sl.corners[i]),
                _ => shift(sl, input, d),
            }
            return s;
        };
        if what == What::Resize {
            (f.w, f.h) = ((f.w + d[0]).max(4.0), (f.h + d[1]).max(4.0));
        } else {
            (f.x, f.y) = (f.x + d[0], f.y + d[1]);
        }
        s
    }
}

// ---------- shapes ----------
fn quad([x, y, w, h]: [f64; 4]) -> [Pt; 4] {
    [[x, y], [x + w, y], [x + w, y + h], [x, y + h]]
}

fn shape(sl: &Slice, input: bool) -> Vec<Pt> {
    if input { quad(sl.input).to_vec() } else { sl.outline() }
}

/// A point of the slice's own square, in the composition.
fn inside_out(sl: &Slice, [a, b]: Pt) -> Pt {
    [sl.input[0] + a * sl.input[2], sl.input[1] + b * sl.input[3]]
}

/// x, y, width, height
fn bounds(list: &[Pt]) -> [f64; 4] {
    let side = |k: usize| list.iter().map(|p| p[k]).fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v), b.max(v)));
    let ((l, r), (t, b)) = (side(0), side(1));
    [l, t, r - l, b - t]
}

fn shift(sl: &mut Slice, input: bool, d: Pt) {
    if input {
        (sl.input[0], sl.input[1]) = (sl.input[0] + d[0], sl.input[1] + d[1]);
        return;
    }
    let list = sl.warp.as_mut().map_or(&mut sl.corners[..], |w| &mut w.points);
    list.iter_mut().for_each(|p| *p = [p[0] + d[0], p[1] + d[1]]);
}

fn put_at(sl: &mut Slice, input: bool, r: [f64; 4]) {
    if input {
        sl.input = r;
    } else {
        (sl.warp, sl.corners) = (None, quad(r));
    }
}

/// The four corners anew, in the same way of warping.
fn fit(sl: &mut Slice, corners: [Pt; 4]) {
    sl.corners = corners;
    if let Some(w) = sl.warp.take() {
        sl.warp = Some(sl.make_warp(&w.mode, w.cols, w.rows));
    }
}

fn copy_of(sl: &Slice) -> Slice {
    Slice { id: uid(), name: format!("{} copy", sl.name), ..sl.clone() }
}

// ---------- changes ----------
/// A change that can be undone.
fn act(cx: &Cx, f: impl FnOnce(&mut Session, &mut State) + 'static) {
    cx.state(|s, st| {
        st.adv.remember(&s.screens);
        f(s, st);
    });
}

fn on_screen<A: 'static>(i: usize, f: impl FnOnce(&mut Screen, A) + 'static) -> impl FnOnce(&mut Session, A) + 'static {
    move |s, v| done(s.screens.get_mut(i).map(|x| f(x, v)))
}

fn on_slice<A: 'static>(i: usize, k: usize, f: impl FnOnce(&mut Slice, A) + 'static) -> impl FnOnce(&mut Session, A) + 'static {
    on_screen(i, move |s, v| done(s.slices.get_mut(k).map(|x| f(x, v))))
}

fn screen_number(i: usize, f: fn(&mut Screen) -> &mut f64) -> impl Fn(&mut Session, f64) + Clone + 'static {
    move |s, v| done(s.screens.get_mut(i).map(|x| *f(x) = v))
}

fn slice_number(i: usize, k: usize, f: fn(&mut Slice) -> &mut f64) -> impl Fn(&mut Session, f64) + Clone + 'static {
    move |s, v| done(s.screens.get_mut(i).and_then(|x| x.slices.get_mut(k)).map(|x| *f(x) = v))
}

pub fn undo(s: &mut Session, st: &mut State, redo: bool) {
    let a = &mut st.adv;
    let (from, to) = if redo { (&mut a.redo, &mut a.undo) } else { (&mut a.undo, &mut a.redo) };
    if let Some(screens) = from.pop() {
        to.push(std::mem::replace(&mut s.screens, screens));
        a.grab = None;
    }
}

/// Screens, slices and masks can go away while they are selected; windows of screens that are gone close.
pub fn tidy(s: &mut Session, st: &mut State) {
    if s.screens.is_empty() {
        s.screens.push(Screen::new(0, &s.comp, "Output"));
    }
    let a = &mut st.adv;
    a.screen = a.screen.min(s.screens.len() - 1);
    let sc = &s.screens[a.screen];
    a.slice = a.slice.map(|k| k.min(sc.slices.len().saturating_sub(1))).filter(|_| !sc.slices.is_empty());
    a.mask = a.mask.filter(|k| *k < sc.masks.len());
    a.fixture = a.fixture.filter(|k| *k < sc.fixtures.len());
    a.multi.retain(|k| *k < sc.slices.len());
    a.kind = a.kind.min(s.settings.fixture_types.len().saturating_sub(1));
    for name in &st.open {
        if name.strip_prefix("screen:").is_some_and(|id| s.screens.iter().all(|x| x.id != id)) {
            st.out.push((name.clone(), Out::Closed));
        }
    }
}

pub fn open(st: &mut State) {
    presets::look(st, FOLDER.into());
    st.adv.grab = None;
    if st.adv.slice.is_none() && st.adv.mask.is_none() {
        st.adv.slice = Some(0);
    }
}

// ---------- displays ----------
/// The name of a screen's output window.
pub fn window_name(s: &Screen) -> String {
    format!("screen:{}", s.id)
}

/// Show a screen full screen on the display with this number, or in a window.
fn send(s: &mut Session, st: &mut State, i: usize, display: Option<usize>) {
    let Some(sc) = s.screens.get_mut(i) else { return };
    sc.display = display.and_then(|n| st.displays.get(n)).map(|d| d.name.clone());
    show_screen(s, st, i);
}

/// Open the screen where it belongs.
fn show_screen(s: &mut Session, st: &mut State, i: usize) {
    let Some(sc) = s.screens.get(i) else { return };
    let at = sc.display.as_ref().and_then(|name| st.displays.iter().position(|d| d.name == *name));
    s.status = match (&sc.display, at) {
        (Some(d), None) => format!("{d} isn't connected: {} opens in a window.", sc.name),
        (Some(d), _) => format!("{} is full screen on {d}.", sc.name),
        _ => format!("{} is open in a window. In it, F is full screen.", sc.name),
    };
    st.out.push((window_name(sc), at.map_or(Out::Window, Out::Display)));
}

/// Where a screen can go.
pub fn displays(ui: &mut Ui, cx: &Cx, i: usize) {
    let Some(s) = cx.s.screens.get(i) else { return };
    let open = cx.st.open.contains(&window_name(s));
    let item = |ui: &mut Ui, text: &str, checked: bool, enabled: bool| cx.item_wide(ui, 360.0, &format!("send:{i}:{text}"), text, "", checked, enabled);
    for (n, d) in cx.st.displays.iter().enumerate() {
        if item(ui, &format!("Full screen on {} ({} × {})", d.name, d.size.0, d.size.1), open && s.display.as_ref() == Some(&d.name), true) {
            cx.state(move |s, st| send(s, st, i, Some(n)));
        }
    }
    if cx.st.displays.len() < 2 {
        cx.menu_head(ui, "Connected projectors show up here");
    }
    cx.menu_line(ui);
    if item(ui, "Open in a window", open && s.display.is_none(), true) {
        cx.state(move |s, st| send(s, st, i, None));
    }
    if item(ui, "Close output window", false, open) {
        let name = window_name(s);
        cx.state(move |_, st| st.out.push((name, Out::Closed)));
    }
}

// ---------- presets and import ----------
fn use_screens(s: &mut Session, st: &mut State, screens: Vec<Screen>) {
    st.adv.remember(&s.screens);
    s.screens = screens;
    st.adv.pick(0, Some(0), None);
}

pub fn choose_import(st: &mut State) {
    show::pick(st, show::Pick::Files(vec!["xml"]), |s, st, p| import(s, st, p[0].clone()));
}

/// An Advanced Output preset saved by Resolume Arena.
pub fn import(s: &mut Session, st: &mut State, path: PathBuf) {
    let comp = s.comp.clone();
    st.jobs.aside(move || {
        let r = crate::files::advanced_output(&path).and_then(|t| resolume::import_advanced_output(&t, &comp));
        move |s: &mut Session, st: &mut State| match r {
            Err(e) => s.status = format!("Couldn't import: {e}"),
            Ok(mut r) => {
                let was = |s: &Screen| s.extra.get("resolumeDisplay").and_then(|v| v.as_str()).filter(|d| !d.is_empty()).map(String::from);
                for x in &mut r.screens {
                    x.display = was(x).filter(|d| st.displays.iter().any(|o| o.name == *d));
                }
                let slices: usize = r.screens.iter().map(|x| x.slices.len()).sum();
                let mut lines = vec![format!("{} screens with {slices} slices:", r.screens.len())];
                lines.extend(r.screens.iter().map(|x| format!("• {} ({} × {}{})", x.name, x.width, x.height, was(x).map_or(String::new(), |d| format!(", was on \"{d}\"")))));
                if r.screens.iter().any(|x| was(x).is_some() && x.display.is_none()) {
                    lines.push("Choose the display for each screen in Output › Advanced…: displays have other names on other computers.".into());
                }
                if !r.notes.is_empty() {
                    lines.push("Not carried over exactly:".into());
                    lines.extend(r.notes.iter().map(|n| format!("• {n}")));
                }
                use_screens(s, st, r.screens);
                show::tell(st, "Imported from Resolume", lines);
            }
        }
    });
}

fn preset_menu(ui: &mut Ui, cx: &Cx) {
    presets::save_items(ui, cx, FOLDER, "My setup", |s| serde_json::to_value(&s.screens).unwrap_or_default());
    if cx.item(ui, "Import Resolume preset (.xml)…") {
        cx.state(|_, st| choose_import(st));
    }
    if !cx.st.presets.is_empty() {
        cx.menu_line(ui);
        cx.menu_head(ui, "Load");
    }
    presets::load_items(ui, cx, FOLDER, |s, st, v| {
        let screens = open_screens(v, &s.comp)?;
        if screens.is_empty() {
            return Err("there is no screen in it.".into());
        }
        use_screens(s, st, screens);
        Ok(())
    });
}

// ---------- the window ----------
pub fn window(ui: &Ui, cx: &Cx) {
    menu::window(ui, cx, "Advanced Output", vec2(1400.0, 820.0), |ui, r| {
        cx.steps.set(Steps::Outputs);
        let mut top = rect(r.left(), r.top(), r.width(), 24.0);
        for (name, input) in [("Input Selection", true), ("Output Transformation", false)] {
            if tab(ui, cx, &format!("adv:{name}"), cut_left(&mut top, 170.0), name, cx.st.adv.input == input) {
                cx.state(move |_, st| st.adv.input = input);
            }
        }
        let i = cx.st.adv.screen;
        let button = |ui: &Ui, top: &mut Rect, name: &str, on: bool, tip: &str| cx.button_response(ui, &format!("adv:{name}"), cut_right(top, text_width(ui, name, 12.0) + 18.0), Face::Text(name), Look::new(5.0).on(on, accent()), tip);
        if cx.s.screens.get(i).is_some_and(|s| s.kind == "Output") {
            let res = button(ui, &mut top, "Send to display", true, "The selected screen on a projector, full screen, or in a window");
            egui::Popup::menu(&res).show(|ui| displays(ui, cx, i));
        }
        let res = button(ui, &mut top, "Presets", false, "Save, load and share output setups");
        egui::Popup::menu(&res).show(|ui| preset_menu(ui, cx));
        if button(ui, &mut top, "Undo", false, "⌘Z").clicked() {
            cx.state(|s, st| undo(s, st, false));
        }
        if button(ui, &mut top, "Guides", cx.st.adv.guides, "Lines over the picture").clicked() {
            cx.state(|_, st| st.adv.guides = !st.adv.guides);
        }
        if button(ui, &mut top, "Test Card", cx.s.settings.output.test_card, "Every screen shows a test picture, to focus and line up the projectors").clicked() {
            cx.act(|s| s.settings.output.test_card = !s.settings.output.test_card);
        }

        let body = Rect::from_min_max(pos2(r.left(), top.bottom() + 6.0), r.max);
        let left = rect(body.left(), body.top(), 230.0, body.height());
        let right = Rect::from_min_max(pos2(body.right() - 330.0, body.top()), body.max);
        let middle = Rect::from_min_max(pos2(left.right() + 6.0, body.top()), pos2(right.left() - 6.0, body.bottom() - 22.0));
        if let Some(s) = cx.s.screens.get(i) {
            inside(ui, middle, |ui| canvas(ui, cx, middle, i, s));
            let text = match (&*s.kind, cx.st.adv.input) {
                ("DMX", _) => "Put the lights over the composition: each one takes the colours under it.",
                (_, true) => "Drag a slice to move it, its corners to resize it. Polygon: double click adds a point, right click removes one.",
                _ => "Drag the corners or the grid points onto the surface. Mask: double click adds a point, right click removes one.",
            };
            label(ui, rect(middle.left(), middle.bottom() + 2.0, middle.width(), 20.0), text, font(11.5), DIM, Align2::CENTER_CENTER);
            scroll(ui, right, "adv props", |ui| props(&mut Rows::new(cx, ui, Of::Comp, "adv"), i, s));
        }
        scroll(ui, left, "adv list", |ui| list(&mut Rows::new(cx, ui, Of::Comp, "adv")));
        keys(ui, cx);
        cx.steps.set(Steps::Show);
    });
}

fn keys(ui: &Ui, cx: &Cx) {
    let a = &cx.st.adv;
    if cx.st.ask.is_some() || cx.st.rename.is_some() || cx.st.start.is_some() || ui.ctx().text_edit_focused() || egui::Popup::is_any_open(ui.ctx()) {
        return;
    }
    let (i, input, picked) = (a.screen, a.input, a.picked());
    let slices = a.mask.is_none() && !picked.is_empty() && cx.s.screens.get(i).is_some_and(|s| s.kind != "DMX");
    let pressed: Vec<(egui::Key, egui::Modifiers)> = ui.input(|i| i.events.iter().filter_map(|e| if let egui::Event::Key { key, pressed: true, modifiers, .. } = e { Some((*key, *modifiers)) } else { None }).collect());
    for (key, m) in pressed {
        let far = if m.shift { 10.0 } else { 1.0 };
        let by = match key {
            egui::Key::ArrowLeft => Some([-far, 0.0]),
            egui::Key::ArrowRight => Some([far, 0.0]),
            egui::Key::ArrowUp => Some([0.0, -far]),
            egui::Key::ArrowDown => Some([0.0, far]),
            _ => None,
        };
        let picked = picked.clone();
        match (key, by) {
            (egui::Key::Z, _) if m.command => cx.state(move |s, st| undo(s, st, m.shift)),
            _ if !slices => {}
            (_, Some(d)) => act(cx, move |s, _| picked.iter().for_each(|k| shift(&mut s.screens[i].slices[*k], input, d))),
            (egui::Key::D, _) if m.command => act(cx, move |s, st| duplicate(s, st, i, &picked)),
            (egui::Key::Backspace | egui::Key::Delete, _) => act(cx, move |s, st| {
                let mut k = 0;
                s.screens[i].slices.retain(|_| {
                    k += 1;
                    !picked.contains(&(k - 1))
                });
                st.adv.multi.clear();
            }),
            _ => {}
        }
    }
}

/// Copies of slices, on top of the others.
fn duplicate(s: &mut Session, st: &mut State, i: usize, picked: &[usize]) {
    let list = &mut s.screens[i].slices;
    let new: Vec<_> = picked.iter().map(|k| copy_of(&list[*k])).collect();
    list.extend(new);
    st.adv.pick(i, Some(list.len() - 1), None);
}

// ---------- the list ----------
enum Hit {
    Toggle,
    Pick,
    Button(usize),
}

/// A line of the list: a check, a name and buttons.
fn entry(p: &mut Rows, id: &str, text: &str, col: Color32, (enabled, on): (Option<bool>, bool), indent: f32, buttons: &[(Face, &str, &str)]) -> Option<Hit> {
    let mut r = p.room(24.0)?;
    let cx = p.cx;
    let mut hit = None;
    r = Rect::from_min_max(pos2(r.left() + indent, r.top()), pos2(r.right(), r.bottom() - 2.0));
    fill(p.ui, r, if on { accent() } else { PANEL2 });
    let ink = if on { BLACK } else { col };
    for (i, (face, what, tip)) in buttons.iter().enumerate().rev() {
        let w = if let Face::Text(t) = face { text_width(p.ui, t, 11.0) + 12.0 } else { 22.0 };
        if cx.button(p.ui, &format!("adv:{id}:{what}"), cut_right(&mut r, w).shrink2(vec2(0.0, 2.0)), *face, if matches!(face, Face::Cross) { Look::new(3.2).eject() } else { Look::new(4.4) }, tip) {
            hit = Some(Hit::Button(i));
        }
    }
    if let Some(yes) = enabled {
        let c = cut_left(&mut r, 20.0);
        let b = Rect::from_center_size(c.center(), vec2(13.0, 13.0));
        let res = cx.area(p.ui, &format!("adv:{id}:on"), c, Sense::click());
        fill(p.ui, b, INSET);
        frame(p.ui, b, 1.0, FAINT);
        if yes {
            let m = b.center();
            p.ui.painter().line(vec![m + vec2(-3.5, 0.0), m + vec2(-1.0, 3.0), m + vec2(4.0, -3.5)], Stroke::new(1.8, accent()));
        }
        if res.clicked() {
            hit = Some(Hit::Toggle);
        }
    }
    let res = cx.area(p.ui, &format!("adv:{id}"), r, Sense::click());
    label(p.ui, r, text, medium(12.0), ink, Align2::LEFT_CENTER);
    if res.clicked() {
        hit = Some(Hit::Pick);
    }
    hit
}

fn list(p: &mut Rows) {
    let cx = p.cx;
    let (a, screens) = (&cx.st.adv, &cx.s.screens);
    let i = a.screen;
    let lights = screens.get(i).is_some_and(|s| s.kind == "DMX");
    let Some(mut r) = p.room(26.0) else { return };
    let mut button = |ui: &Ui, name: &str, tip: &str| cx.button_response(ui, &format!("adv:{name}"), cut_left(&mut r, 66.0).shrink2(vec2(0.0, 2.0)), Face::Text(name), Look::new(4.8), tip);
    let res = button(p.ui, "+ Screen", "");
    egui::Popup::menu(&res).show(|ui| {
        for (text, kind) in [("Screen (a display or a window)", "Output"), ("Virtual Screen (only an input for slices)", "Virtual"), ("Lumiverse (DMX lights)", "DMX")] {
            if cx.item(ui, text) {
                act(cx, move |s, st| {
                    s.screens.push(Screen::new(s.screens.len(), &s.comp, kind));
                    st.adv.pick(s.screens.len() - 1, Some(0), None);
                });
            }
        }
    });
    if !lights && button(p.ui, "+ Slice", "").clicked() {
        act(cx, move |s, st| {
            let sc = &mut s.screens[i];
            let half = |w: f64, h: f64| [w * 0.25, h * 0.25, w * 0.5, h * 0.5];
            let n = Slice { input: half(s.comp.width, s.comp.height), corners: quad(half(sc.width, sc.height)), ..Slice::new(&format!("Slice {}", sc.slices.len() + 1), sc.width, sc.height, &s.comp) };
            sc.slices.push(n);
            st.adv.pick(i, Some(sc.slices.len() - 1), None);
        });
    }
    if !lights && button(p.ui, "+ Mask", "Blacks out a part of the screen").clicked() {
        act(cx, move |s, st| {
            let sc = &mut s.screens[i];
            let points = quad([sc.width * 0.4, sc.height * 0.4, sc.width * 0.2, sc.height * 0.2]).to_vec();
            sc.masks.push(Mask { id: uid(), name: format!("Mask {}", sc.masks.len() + 1), enabled: true, invert: false, points });
            st.adv.pick(i, st.adv.slice, Some(sc.masks.len() - 1));
            st.adv.input = false;
        });
    }

    for (si, s) in screens.iter().enumerate() {
        let open = cx.st.open.contains(&window_name(s));
        let what = match &*s.kind {
            "Virtual" => " (Virtual)",
            "DMX" => " (DMX)",
            _ if open => " • on",
            _ => "",
        };
        let del: &[_] = if screens.len() > 1 { &[(Face::Cross, "delete", "Delete the screen")] } else { &[] };
        match entry(p, &format!("screen:{si}"), &format!("{}{what}", s.name), if si == i { accent() } else { TEXT }, (Some(s.enabled), si == i && a.slice.is_none() && a.mask.is_none() && a.fixture.is_none()), 0.0, del) {
            Some(Hit::Toggle) => act(cx, move |s, _| s.screens[si].enabled = !s.screens[si].enabled),
            Some(Hit::Pick) => cx.state(move |_, st| st.adv.pick(si, Some(0), None)),
            Some(Hit::Button(_)) => act(cx, move |s, st| {
                s.screens.remove(si);
                st.adv.pick(0, Some(0), None);
            }),
            None => {}
        }
        if si != i {
            continue;
        }
        for (k, sl) in s.slices.iter().enumerate() {
            let on = a.mask.is_none() && (a.slice == Some(k) || a.multi.contains(&k));
            match entry(p, &format!("slice:{k}"), &sl.name, TEXT, (Some(sl.enabled), on), 14.0, &[(Face::Text("Copy"), "copy", "Duplicate the slice"), (Face::Cross, "delete", "Delete the slice")]) {
                Some(Hit::Toggle) => act(cx, move |s, _| s.screens[i].slices[k].enabled ^= true),
                Some(Hit::Pick) => {
                    let more = p.ui.input(|i| i.modifiers.shift || i.modifiers.command);
                    cx.state(move |_, st| {
                        let a = &mut st.adv;
                        let mut multi = if more { if a.multi.is_empty() { a.picked() } else { a.multi.clone() } } else { vec![] };
                        if more {
                            match multi.iter().position(|x| *x == k) {
                                Some(at) if multi.len() > 1 => drop(multi.remove(at)),
                                Some(_) => {}
                                None => multi.push(k),
                            }
                        }
                        a.pick(i, Some(multi.last().copied().unwrap_or(k)), None);
                        a.multi = multi;
                    });
                }
                Some(Hit::Button(0)) => act(cx, move |s, st| {
                    let new = copy_of(&s.screens[i].slices[k]);
                    s.screens[i].slices.insert(k + 1, new);
                    st.adv.pick(i, Some(k + 1), None);
                }),
                Some(Hit::Button(_)) => act(cx, move |s, st| {
                    s.screens[i].slices.remove(k);
                    st.adv.multi.clear();
                }),
                None => {}
            }
        }
        for (k, m) in s.masks.iter().enumerate() {
            match entry(p, &format!("mask:{k}"), &m.name, MASK, (Some(m.enabled), a.mask == Some(k)), 14.0, &[(Face::Cross, "delete", "Delete the mask")]) {
                Some(Hit::Toggle) => act(cx, move |s, _| s.screens[i].masks[k].enabled ^= true),
                Some(Hit::Pick) => cx.state(move |_, st| {
                    st.adv.pick(i, st.adv.slice, Some(k));
                    st.adv.input = false;
                }),
                Some(Hit::Button(_)) => act(cx, move |s, st| {
                    s.screens[i].masks.remove(k);
                    st.adv.mask = None;
                }),
                None => {}
            }
        }
        for (k, f) in s.fixtures.iter().enumerate() {
            let n = cx.s.settings.fixture_types.iter().find(|t| t.name == f.kind).map_or(1, FixtureType::channels);
            match entry(p, &format!("fixture:{k}"), &format!("{}  {}–{}", f.name, f.address, (f.address + n - 1).min(512)), TEXT, (None, a.fixture == Some(k)), 14.0, &[(Face::Cross, "delete", "Remove the light")]) {
                Some(Hit::Pick) => cx.state(move |_, st| st.adv.fixture = Some(k)),
                Some(_) => act(cx, move |s, st| {
                    s.screens[i].fixtures.remove(k);
                    st.adv.fixture = None;
                }),
                None => {}
            }
        }
    }
}

// ---------- properties ----------
/// Two or more numbers to type in one line.
fn typed(p: &mut Rows, name: &str, list: &[(&str, f64)], (min, max): (f64, f64), set: impl Fn(&mut Session, usize, f64) + Clone + 'static) {
    let Some(mut r) = p.line(name, LINE) else { return };
    for (n, (what, v)) in list.iter().enumerate() {
        let set = set.clone();
        let v = (v * 10.0).round() / 10.0;
        p.cx.field(p.ui, &p.name(&format!("{name}={what}")), cut_left(&mut r, 66.0), v, &v.to_string(), font(12.0), INSET, what, move |s, v| set(s, n, v.clamp(min, max)));
    }
}

const ANY: (f64, f64) = (-20000.0, 20000.0);

fn props(p: &mut Rows, i: usize, s: &Screen) {
    let cx = p.cx;
    p.section("Screen", "Screen");
    p.text("Name", &s.name, 1, on_screen(i, |s, v| s.name = v));
    p.pair("Size", (s.width, s.height), (16.0, 7680.0), "", move |s, n, v| done(s.screens.get_mut(i).map(|x| *if n == 0 { &mut x.width } else { &mut x.height } = v)));
    if s.kind == "DMX" {
        return lights(p, i, s);
    }
    if s.kind == "Virtual" {
        p.hint("A virtual screen has no output of its own. Slices of other screens can take it as their input.", DIM);
    } else {
        let mut names = vec!["Window".to_string()];
        names.extend(cx.st.displays.iter().map(|d| format!("{} ({} × {})", d.name, d.size.0, d.size.1)));
        let mut at = s.display.as_ref().map_or(0, |d| cx.st.displays.iter().position(|x| x.name == *d).map_or(names.len(), |n| n + 1));
        if at == names.len() {
            names.push(format!("{} (not connected)", s.display.as_deref().unwrap_or("")));
        }
        at = at.min(names.len() - 1);
        let ids: Vec<Option<String>> = std::iter::once(None).chain(cx.st.displays.iter().map(|d| Some(d.name.clone()))).collect();
        p.pick_nth("Display", &names.iter().map(|n| &**n).collect::<Vec<_>>(), at, "Where the screen goes, full screen", on_screen(i, move |s, n: usize| done(ids.get(n).map(|d| s.display.clone_from(d)))));
        let open = cx.st.open.contains(&window_name(s));
        match p.buttons("", &[(Face::Text(if s.display.is_some() { "Go full screen" } else { "Open window" }), "open", !open), (Face::Text("Close"), "close", false)], "") {
            Some(0) => cx.state(move |s, st| show_screen(s, st, i)),
            Some(_) => {
                let name = window_name(s);
                cx.state(move |_, st| st.out.push((name, Out::Closed)));
            }
            None => {}
        }
    }
    p.section("Adjustments", "Adjustments");
    p.number_with(num("Opacity", "", 0.0, 1.0, 1.0).still(), s.opacity, screen_number(i, |s| &mut s.opacity));
    p.number_with(num("Brightness", "", -1.0, 1.0, 0.0).still(), s.brightness, screen_number(i, |s| &mut s.brightness));
    p.number_with(num("Contrast", "", 0.0, 2.0, 1.0).still(), s.contrast, screen_number(i, |s| &mut s.contrast));
    p.number_with(num("Red", "", 0.0, 2.0, 1.0).still(), s.red, screen_number(i, |s| &mut s.red));
    p.number_with(num("Green", "", 0.0, 2.0, 1.0).still(), s.green, screen_number(i, |s| &mut s.green));
    p.number_with(num("Blue", "", 0.0, 2.0, 1.0).still(), s.blue, screen_number(i, |s| &mut s.blue));

    let a = &cx.st.adv;
    if let Some((k, m)) = a.mask.and_then(|k| Some((k, s.masks.get(k)?))) {
        p.section("Mask", "Mask");
        p.text("Name", &m.name, 1, on_screen(i, move |s, v| s.masks[k].name = v));
        p.check("Invert", "black everywhere outside the shape", m.invert, on_screen(i, move |s, v| s.masks[k].invert = v));
        return p.hint(&format!("{} points, {POINTS} at most.", m.points.len()), DIM);
    }
    if a.multi.len() > 1 {
        return several(p, i, s);
    }
    match a.slice.and_then(|k| Some((k, s.slices.get(k)?))) {
        Some((k, sl)) => slice(p, i, k, sl),
        None => p.hint("Add a slice with + Slice.", DIM),
    }
}

/// Several slices: line them up with the first.
fn several(p: &mut Rows, i: usize, s: &Screen) {
    let (cx, input, list) = (p.cx, p.cx.st.adv.input, p.cx.st.adv.multi.clone());
    p.section(&format!("{} slices", list.len()), "Several");
    let words = |w: &[&'static str]| w.iter().map(|t| (Face::Text(t), *t, false)).collect::<Vec<_>>();
    let [x, y, w, h] = bounds(&shape(&s.slices[list[0]], input));
    if let Some(n) = p.buttons("Align", &words(&["Left", "Right", "Top", "Bottom", "Centre"]), "In line with the slice that was picked first") {
        let list = list.clone();
        act(cx, move |s, _| {
            for k in &list[1..] {
                let sl = &mut s.screens[i].slices[*k];
                let b = bounds(&shape(sl, input));
                let d = [[x - b[0], 0.0], [x + w - b[0] - b[2], 0.0], [0.0, y - b[1]], [0.0, y + h - b[1] - b[3]], [x + w / 2.0 - b[0] - b[2] / 2.0, y + h / 2.0 - b[1] - b[3] / 2.0]][n];
                shift(sl, input, d);
            }
        });
    }
    let names: &[&'static str] = if input { &["Soft edge", "Size"] } else { &["Soft edge"] };
    if let Some(n) = p.buttons("Match", &words(names), "The same as the slice that was picked first") {
        act(cx, move |s, _| {
            let all = &mut s.screens[i].slices;
            let first = all[list[0]].clone();
            for k in &list[1..] {
                if n == 0 {
                    all[*k].soft = first.soft.clone();
                } else {
                    (all[*k].input[2], all[*k].input[3]) = (first.input[2], first.input[3]);
                }
            }
        });
    }
}

fn slice(p: &mut Rows, i: usize, k: usize, sl: &Slice) {
    let cx = p.cx;
    let (comp, screens) = (&cx.s.comp, &cx.s.screens);
    p.section("Slice", "Slice");
    p.text("Name", &sl.name, 1, on_slice(i, k, |s, v| s.name = v));
    let of = |kind: &str, id: Option<&String>| SliceSource { kind: kind.into(), id: id.cloned() };
    let mut from = vec![("Composition".to_string(), of("composition", None))];
    from.extend(comp.layers.iter().enumerate().map(|(n, l)| (format!("Layer: {}", M::layer_name(comp, n)), of("layer", Some(&l.id)))));
    from.extend(comp.groups.iter().map(|g| (format!("Group: {}", g.name), of("group", Some(&g.id)))));
    from.push(("Preview monitor".into(), of("preview", None)));
    from.extend(screens.iter().enumerate().filter(|(n, s)| *n != i && s.kind != "DMX").map(|(_, s)| (format!("Screen: {}", s.name), of("screen", Some(&s.id)))));
    let names: Vec<&str> = from.iter().map(|f| &*f.0).collect();
    let now = from.iter().position(|f| f.1 == sl.source).unwrap_or(0);
    let from: Vec<_> = from.iter().map(|f| f.1.clone()).collect();
    p.pick_nth("Input", &names, now, "What this slice shows. A layer or a group comes without the effects of the composition.", on_slice(i, k, move |s, n: usize| s.source = from[n].clone()));

    let mut r = p.section("Input Selection", "Input Selection");
    if p.end_button(&mut r, "Full", "The whole composition") {
        act(cx, move |s, _| s.screens[i].slices[k].input = [0.0, 0.0, s.comp.width, s.comp.height]);
    }
    let set = |first: usize, least: f64| move |s: &mut Session, n: usize, v: f64| s.screens[i].slices[k].input[first + n] = v.max(least);
    typed(p, "Left / Top", &[("Left", sl.input[0]), ("Top", sl.input[1])], ANY, set(0, ANY.0));
    typed(p, "Width / Height", &[("Width", sl.input[2]), ("Height", sl.input[3])], ANY, set(2, 4.0));
    if let Some(n) = p.buttons("Flip", &[(Face::Text("Horizontal"), "Horizontal", sl.flip_h), (Face::Text("Vertical"), "Vertical", sl.flip_v)], "") {
        cx.edit(move |s| {
            let sl = &mut s.screens[i].slices[k];
            *if n == 0 { &mut sl.flip_h } else { &mut sl.flip_v } ^= true;
        });
    }
    p.number_with(num("Rotate", "", -180.0, 180.0, 0.0).step(1.0).shown(1.0, 0, "°").still(), sl.rotation, slice_number(i, k, |s| &mut s.rotation));
    p.seg("Shape", &["Rectangle", "Polygon"], usize::from(sl.poly.is_some()), "A polygon shows only what is inside its points", on_slice(i, k, |s, n: usize| {
        s.poly = (n == 1).then(|| s.poly.take().unwrap_or(vec![[0.5, 0.05], [0.95, 0.4], [0.78, 0.95], [0.22, 0.95], [0.05, 0.4]]));
    }));
    if sl.poly.is_some() {
        p.check("Invert", "only what is outside the points", sl.poly_invert, on_slice(i, k, |s, v| s.poly_invert = v));
    }

    let mut r = p.section("Output Transformation", "Output Transformation");
    if p.end_button(&mut r, "Fit screen", "The whole screen") {
        act(cx, move |s, _| {
            let sc = &mut s.screens[i];
            fit(&mut sc.slices[k], quad([0.0, 0.0, sc.width, sc.height]));
        });
    }
    let ways = ["Perspective", "Linear", "Bezier"];
    let now = sl.warp.as_ref().and_then(|w| ways.iter().position(|m| *m == w.mode)).unwrap_or(0);
    p.seg("Warping", &ways, now, "Perspective: four corners. Linear: a grid with straight lines. Bezier: a grid with smooth curves.", on_slice(i, k, move |s, n: usize| match (&mut s.warp, n) {
        (None, 0) => {}
        (Some(w), 0) => {
            s.corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]].map(|[u, v]| w.point(u, v));
            s.warp = None;
        }
        (Some(w), n) => w.mode = ways[n].into(),
        (None, n) => s.warp = Some(s.make_warp(ways[n], 2, 2)),
    }));
    if let Some(w) = &sl.warp {
        for (name, now, cols) in [("Columns", w.cols, true), ("Rows", w.rows, false)] {
            if let Some(n) = p.buttons(name, &[(Face::Text("−"), "−", false), (Face::Text(&now.to_string()), "now", false), (Face::Text("+"), "+", false)], "The grid keeps its shape").filter(|n| *n != 1) {
                let to = if n == 0 { now - 1 } else { now + 1 }.clamp(1, 8);
                cx.edit(move |s| {
                    let sl = &mut s.screens[i].slices[k];
                    let Some(Warp { mode, cols: c, rows: r, .. }) = sl.warp.clone() else { return };
                    sl.warp = Some(if cols { sl.make_warp(&mode, to, r) } else { sl.make_warp(&mode, c, to) });
                });
            }
        }
    } else {
        for (n, name) in ["Top left", "Top right", "Bottom right", "Bottom left"].into_iter().enumerate() {
            typed(p, name, &[("X", sl.corners[n][0]), ("Y", sl.corners[n][1])], ANY, move |s, xy, v| s.screens[i].slices[k].corners[n][xy] = v);
        }
    }
    p.number_with(num("Brightness", "", 0.0, 2.0, 1.0).still().tip("To even out projectors that are not equally bright"), sl.brightness, slice_number(i, k, |s| &mut s.brightness));

    let so = &sl.soft;
    p.section("Edge Blending", "Edge Blending");
    p.check("Enable", "blend projectors that overlap", so.enabled, on_slice(i, k, |s, v| s.soft.enabled = v));
    p.number_with(num("Left", "", 0.0, 0.5, 0.0).still(), so.left, slice_number(i, k, |s| &mut s.soft.left));
    p.number_with(num("Right", "", 0.0, 0.5, 0.0).still(), so.right, slice_number(i, k, |s| &mut s.soft.right));
    p.number_with(num("Top", "", 0.0, 0.5, 0.0).still(), so.top, slice_number(i, k, |s| &mut s.soft.top));
    p.number_with(num("Bottom", "", 0.0, 0.5, 0.0).still(), so.bottom, slice_number(i, k, |s| &mut s.soft.bottom));
    p.number_with(num("Power", "", 0.1, 8.0, 2.0).still(), so.power, slice_number(i, k, |s| &mut s.soft.power));
    p.number_with(num("Luminance", "", 0.0, 1.0, 0.5).still(), so.luminance, slice_number(i, k, |s| &mut s.soft.luminance));
    p.number_with(num("Gamma", "", 0.2, 4.0, 2.2).still(), so.gamma, slice_number(i, k, |s| &mut s.soft.gamma));
    p.number_with(num("Black Level", "", 0.0, 0.3, 0.0).still().tip("Lifts the black outside the overlap to match the brighter black inside it"), so.black, slice_number(i, k, |s| &mut s.soft.black));
}

/// A Lumiverse: its lights, and the kinds of light there are.
fn lights(p: &mut Rows, i: usize, s: &Screen) {
    let cx = p.cx;
    let (dmx, types) = (&cx.s.settings.dmx, &cx.s.settings.fixture_types);
    p.section("Lumiverse", "Lumiverse");
    typed(p, "Universe", &[("Art-Net", s.universe.into())], (0.0, 32767.0), move |s, _, v| s.screens[i].universe = v.round() as u16);
    p.number_with(num("Brightness", "", 0.0, 1.0, 1.0).still(), s.opacity, screen_number(i, |s| &mut s.opacity));
    let to = if dmx.host.trim().is_empty() { "the whole network" } else { &dmx.host };
    if dmx.output {
        p.hint(&format!("Sending to {to}."), accent());
    } else if p.buttons("DMX output", &[(Face::Text("Switch on"), "on", false)], "Art-Net, see Preferences › DMX").is_some() {
        cx.act(|s| s.settings.dmx.output = true);
    }
    let names: Vec<&str> = types.iter().map(|t| &*t.name).collect();
    if let Some(r) = p.line("Add a light", LINE) {
        if let Some(n) = cx.choose(p.ui, &p.name("Add"), r, &names, "Choose a kind…", 12.0, "") {
            act(cx, move |s, st| {
                let (types, sc) = (&s.settings.fixture_types, &mut s.screens[i]);
                let mut f = new_fixture(&types[n], sc.fixtures.len() + 1, s.comp.width, s.comp.height);
                // its channels come right after those of the others
                let end = |f: &crate::rules::output::Fixture| f.address + types.iter().find(|t| t.name == f.kind).map_or(1, FixtureType::channels);
                f.address = sc.fixtures.iter().map(end).max().unwrap_or(1).min(512);
                sc.fixtures.push(f);
                st.adv.fixture = Some(sc.fixtures.len() - 1);
            });
        }
    }
    if let Some((k, f)) = cx.st.adv.fixture.and_then(|k| Some((k, s.fixtures.get(k)?))) {
        p.section("Light", "Light");
        p.text("Name", &f.name, 1, on_screen(i, move |s, v| s.fixtures[k].name = v));
        p.pick("Kind", &names, &f.kind, "", on_screen(i, move |s, v| s.fixtures[k].kind = v));
        typed(p, "Start channel", &[("Channel", f.address as f64)], (1.0, 512.0), move |s, _, v| s.screens[i].fixtures[k].address = v.round() as usize);
        typed(p, "Left / Top", &[("Left", f.x), ("Top", f.y)], ANY, move |s, n, v| {
            let f = &mut s.screens[i].fixtures[k];
            *if n == 0 { &mut f.x } else { &mut f.y } = v;
        });
        typed(p, "Width / Height", &[("Width", f.w), ("Height", f.h)], (2.0, ANY.1), move |s, n, v| {
            let f = &mut s.screens[i].fixtures[k];
            *if n == 0 { &mut f.w } else { &mut f.h } = v;
        });
    }

    // the kinds are preferences, not a part of the setup
    cx.steps.set(Steps::None);
    p.section("Kinds of light", "Kinds of light");
    let at = cx.st.adv.kind;
    if let Some(mut r) = p.line("Edit", LINE) {
        if p.end_button(&mut r, "Delete", "") && types.len() > 1 {
            cx.act(move |s| drop(s.settings.fixture_types.remove(at)));
        }
        if p.end_button(&mut r, "New", "") {
            cx.state(|s, st| {
                let t = &mut s.settings.fixture_types;
                let name = (t.len() + 1..).map(|n| format!("Light {n}")).find(|n| t.iter().all(|x| x.name != *n)).expect("numbers don't end");
                t.push(FixtureType { name, pixels_x: 1, pixels_y: 1, color_space: "RGB".into(), distribution: DISTRIBUTIONS[0].into(), gamma: 2.2 });
                st.adv.kind = t.len() - 1;
            });
        }
        if let Some(n) = cx.choose(p.ui, &p.name("Edit"), r, &names, names.get(at).unwrap_or(&""), 12.0, "") {
            cx.state(move |_, st| st.adv.kind = n);
        }
    }
    if let Some(t) = types.get(at) {
        let kind = |f: fn(&mut FixtureType, String)| move |s: &mut Session, v: String| f(&mut s.settings.fixture_types[at], v);
        p.text("Name", &t.name, 1, move |s, v| {
            // two kinds with one name could not be told apart
            if v.is_empty() || s.settings.fixture_types.iter().any(|t| t.name == v) {
                return;
            }
            let old = std::mem::replace(&mut s.settings.fixture_types[at].name, v.clone());
            s.screens.iter_mut().flat_map(|s| &mut s.fixtures).filter(|f| f.kind == old).for_each(|f| f.kind.clone_from(&v));
        });
        typed(p, "Pixels", &[("Columns", t.pixels_x as f64), ("Rows", t.pixels_y as f64)], (1.0, 170.0), move |s, n, v| {
            let t = &mut s.settings.fixture_types[at];
            *if n == 0 { &mut t.pixels_x } else { &mut t.pixels_y } = v.round() as usize;
        });
        p.pick("Colours", COLOR_SPACES, &t.color_space, "The channels of a pixel, in their order", kind(|t, v| t.color_space = v));
        p.pick("Order", DISTRIBUTIONS, &t.distribution, "How the pixels follow each other", kind(|t, v| t.distribution = v));
        p.number_with(num("Gamma", "", 1.0, 3.0, 2.2).still(), t.gamma, move |s, v| s.settings.fixture_types[at].gamma = v);
        p.hint(&format!("{} DMX channels.", t.channels()), DIM);
    }
    cx.steps.set(Steps::Outputs);
}

// ---------- the picture ----------
fn canvas(ui: &mut Ui, cx: &Cx, r: Rect, i: usize, s: &Screen) {
    ui.set_clip_rect(r.intersect(ui.clip_rect()));
    let ui = &*ui;
    let (a, comp) = (&cx.st.adv, &cx.s.comp);
    let lights = s.kind == "DMX";
    let input = a.input || lights;
    let (w, h) = if input { (comp.width, comp.height) } else { (s.width, s.height) };
    // room around the picture, for corners that lie on its edge or outside
    let room = r.shrink(22.0);
    let k = (f64::from(room.width()) / w).min(f64::from(room.height()) / h);
    let pic = Rect::from_center_size(r.center(), vec2((w * k) as f32, (h * k) as f32));
    let px = |p: Pt| pic.min + vec2((p[0] * k) as f32, (p[1] * k) as f32);
    let model = |p: Pos2| [f64::from(p.x - pic.left()) / k, f64::from(p.y - pic.top()) / k];
    fill(ui, r, INSET);
    fill(ui, pic, BLACK);
    if let Some(id) = cx.tex.get("edit") {
        ui.painter().image(*id, pic, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
    let res = cx.area(ui, "adv:canvas", r, Sense::click_and_drag());

    let line = |list: &[Pt], closed: bool, col: Color32, width: f32, dashed: bool| {
        let mut q: Vec<Pos2> = list.iter().map(|p| px(*p)).collect();
        q.extend(closed.then(|| q.first().copied()).flatten());
        if dashed {
            ui.painter().extend(egui::Shape::dashed_line(&q, Stroke::new(width, col), 6.0, 4.0));
        } else {
            ui.painter().line(q, Stroke::new(width, col));
        }
    };
    let dots = |list: &[Pt], what: &str, col: Color32| {
        for (n, p) in list.iter().enumerate() {
            let at = Rect::from_center_size(px(*p), vec2(9.0, 9.0));
            fill(ui, at, col);
            cx.targets.borrow_mut().insert(format!("adv:{what}:{n}"), at);
        }
    };
    let grey = Color32::from_gray(200);
    if a.guides {
        for n in 1..10 {
            let (v, col) = (f64::from(n) / 10.0, Color32::from_white_alpha(if n == 5 { 150 } else { 60 }));
            line(&[[w * v, 0.0], [w * v, h]], false, col, 1.0, false);
            line(&[[0.0, h * v], [w, h * v]], false, col, 1.0, false);
        }
    }
    for (n, f) in s.fixtures.iter().enumerate().filter(|_| lights) {
        let on = a.fixture == Some(n);
        let col = if on { accent() } else { grey };
        line(&quad([f.x, f.y, f.w, f.h]), true, col, if on { 2.0 } else { 1.0 }, false);
        ui.painter().text(px([f.x, f.y]) + vec2(2.0, -3.0), Align2::LEFT_BOTTOM, format!("{} @{}", f.name, f.address), medium(11.0), col);
        if on {
            dots(&[[f.x + f.w, f.y + f.h]], "resize", col);
        }
    }
    for (n, sl) in s.slices.iter().enumerate().filter(|_| !lights) {
        let q = shape(sl, input);
        let (one, on) = (a.slice == Some(n), a.mask.is_none() && (a.slice == Some(n) || a.multi.contains(&n)));
        let col = if on { accent() } else { grey };
        line(&q, true, col, if on { 2.0 } else { 1.0 }, !sl.enabled);
        let middle = px(q.iter().fold([0.0, 0.0], |m, p| [m[0] + p[0] / q.len() as f64, m[1] + p[1] / q.len() as f64]));
        ui.painter().text(middle + vec2(1.0, 1.0), Align2::CENTER_CENTER, &sl.name, medium(12.0), BLACK);
        ui.painter().text(middle, Align2::CENTER_CENTER, &sl.name, medium(12.0), col);
        if !on || !one {
            continue;
        }
        match &sl.warp {
            Some(w) if !input => {
                for (n, across) in (0..=w.rows).map(|n| (n, true)).chain((0..=w.cols).map(|n| (n, false))) {
                    let at = |t: i32| if across { w.point(f64::from(t) / 24.0, n as f64 / w.rows as f64) } else { w.point(n as f64 / w.cols as f64, f64::from(t) / 24.0) };
                    line(&(0..=24).map(at).collect::<Vec<_>>(), false, col, 1.0, false);
                }
                dots(&w.points, "point", col);
            }
            _ => dots(&if input { quad(sl.input) } else { sl.corners }, "corner", col),
        }
        if let (true, Some(poly)) = (input, &sl.poly) {
            let q: Vec<Pt> = poly.iter().map(|p| inside_out(sl, *p)).collect();
            line(&q, true, YELLOW, 1.5, false);
            dots(&q, "point", YELLOW);
        }
    }
    for (n, m) in s.masks.iter().enumerate().filter(|_| !input) {
        let on = a.mask == Some(n);
        line(&m.points, true, MASK, if on { 2.0 } else { 1.0 }, !m.enabled);
        if on {
            dots(&m.points, "point", MASK);
        }
    }

    // the mouse
    let near = 10.0 / k;
    let mouse = ui.input(|i| i.pointer.interact_pos()).map(model);
    let down = ui.input(|i| i.pointer.primary_down());
    if let (true, Some(p)) = (pressed(ui, &res), mouse) {
        if let Some((what, n)) = a.hit(s, input, p, near) {
            cx.state(move |s, st| {
                let a = &mut st.adv;
                if matches!(what, What::Fixture | What::Resize) {
                    a.fixture = n;
                } else if n != a.slice || (what == What::Whole && a.mask.is_some_and(|k| !point_in_poly(p[0], p[1], &s.screens[i].masks[k].points))) {
                    a.pick(i, n, None);
                }
                a.grab = Some(Grab { what, from: p, was: s.screens[i].clone(), moved: false });
            });
        }
    } else if let (Some(g), Some(p)) = (&a.grab, mouse) {
        if !down {
            cx.state(|_, st| st.adv.grab = None);
        } else if g.moved || p != g.from {
            cx.state(move |s, st| {
                let a = &mut st.adv;
                let Some(mut g) = a.grab.take() else { return };
                if !std::mem::replace(&mut g.moved, true) {
                    a.remember(&s.screens);
                }
                s.screens[i] = a.dragged(&g.was, g.what, input, [p[0] - g.from[0], p[1] - g.from[1]]);
                a.grab = Some(g);
            });
        }
    }
    let set = a.points(s, input).filter(|q| q.0 != Set::Warp);
    if let (true, Some(p), Some((_, list))) = (res.double_clicked(), mouse, &set) {
        if list.len() < POINTS {
            // on the edge whose middle is nearest
            let far = |n: usize| {
                let (a, b) = (list[n], list[(n + 1) % list.len()]);
                ((a[0] + b[0]) / 2.0 - p[0]).hypot((a[1] + b[1]) / 2.0 - p[1])
            };
            let at = (0..list.len()).min_by(|a, b| far(*a).total_cmp(&far(*b))).unwrap_or(0) + 1;
            act(cx, move |s, st| change_points(&mut s.screens[i], &st.adv, |sl, q| q.insert(at, sl.map_or(p, |sl| [((p[0] - sl[0]) / sl[2]).clamp(0.0, 1.0), ((p[1] - sl[1]) / sl[3]).clamp(0.0, 1.0)]))));
        }
    }
    let mut menu = egui::Popup::context_menu(&res);
    if let (true, Some(p)) = (res.secondary_clicked(), mouse) {
        let point = set.and_then(|(_, list)| Some((list.iter().position(|q| (q[0] - p[0]).abs() < near && (q[1] - p[1]).abs() < near)?, list.len())));
        let over = s.slices.iter().rposition(|sl| point_in_poly(p[0], p[1], &shape(sl, input))).filter(|_| !lights);
        match (point, over) {
            (Some((n, len)), _) => {
                menu = menu.open_memory(Some(egui::SetOpenCommand::Bool(false)));
                if len > 3 {
                    act(cx, move |s, st| change_points(&mut s.screens[i], &st.adv, |_, q| done(q.remove(n))));
                }
            }
            (None, Some(n)) => cx.state(move |_, st| st.adv.pick(i, Some(n), None)),
            (None, None) => menu = menu.open_memory(Some(egui::SetOpenCommand::Bool(false))),
        }
    }
    menu.show(|ui| slice_menu(ui, cx, i, s, input));
}

/// Change the points of the mask, or of the polygon (whose slice's input comes with it).
fn change_points(s: &mut Screen, a: &Adv, f: impl FnOnce(Option<[f64; 4]>, &mut Vec<Pt>)) {
    if let Some(m) = a.mask.and_then(|k| s.masks.get_mut(k)) {
        f(None, &mut m.points);
    } else if let Some(sl) = a.slice.and_then(|k| s.slices.get_mut(k)) {
        let input = sl.input;
        done(sl.poly.as_mut().map(|q| f(Some(input), q)));
    }
}

/// Quick places and sizes for the slice.
fn slice_menu(ui: &mut Ui, cx: &Cx, i: usize, s: &Screen, input: bool) {
    let Some((k, sl)) = cx.st.adv.slice.and_then(|k| Some((k, s.slices.get(k)?))) else { return };
    let comp = &cx.s.comp;
    let (w, h) = if input { (comp.width, comp.height) } else { (s.width, s.height) };
    let [x, y, bw, bh] = bounds(&shape(sl, input));
    let change = |f: Box<dyn FnOnce(&mut Slice)>| act(cx, move |s, _| f(&mut s.screens[i].slices[k]));
    cx.menu_head(ui, &sl.name);
    for (name, d) in [("Center X", [w / 2.0 - x - bw / 2.0, 0.0]), ("Center Y", [0.0, h / 2.0 - y - bh / 2.0]), ("Mirror X", [w - 2.0 * x - bw, 0.0]), ("Mirror Y", [0.0, h - 2.0 * y - bh])] {
        if cx.item(ui, name) {
            change(Box::new(move |sl| shift(sl, input, d)));
        }
    }
    cx.menu_line(ui);
    for (name, r) in [("Left half", [0.0, 0.0, w / 2.0, h]), ("Right half", [w / 2.0, 0.0, w / 2.0, h]), ("Top half", [0.0, 0.0, w, h / 2.0]), ("Bottom half", [0.0, h / 2.0, w, h / 2.0]), ("Whole Area", [0.0, 0.0, w, h])] {
        if cx.item(ui, name) {
            change(Box::new(move |sl| put_at(sl, input, r)));
        }
    }
    cx.menu_line(ui);
    // the place and size it has on the other side, from composition to screen or back
    let (kx, ky) = (s.width / comp.width, s.height / comp.height);
    let [ox, oy, ow, oh] = bounds(&shape(sl, !input));
    let other = if input { [ox / kx, oy / ky, ow / kx, oh / ky] } else { [ox * kx, oy * ky, ow * kx, oh * ky] };
    if cx.item(ui, if input { "Match Output Shape" } else { "Match Input Shape" }) {
        change(Box::new(move |sl| put_at(sl, input, other)));
    }
    for (name, can, to) in [("Bring Forwards", k + 1 < s.slices.len(), k + 1), ("Bring Backwards", k > 0, k.wrapping_sub(1))] {
        if cx.item_as(ui, name, "", false, can) {
            act(cx, move |s, st| {
                s.screens[i].slices.swap(k, to);
                st.adv.slice = Some(to);
            });
        }
    }
    if cx.item_as(ui, "Duplicate", "⌘D", false, true) {
        act(cx, move |s, st| duplicate(s, st, i, &[k]));
    }
}
