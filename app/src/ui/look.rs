//! Colours, text and the controls everything is made of. The colours are those of 0.4.1.
use super::Cx;
use crate::rules::shortcuts::Session;
use std::sync::atomic::{AtomicU32, Ordering};
use egui::{pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Id, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui};

const fn c(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}
pub const BG: Color32 = c(0x0f0f0f);
pub const PANEL: Color32 = c(0x2c2c2c);
pub const PANEL2: Color32 = c(0x242424);
pub const BAR: Color32 = c(0x303030);
pub const CELL: Color32 = c(0x3a3a3a);
pub const HOVER: Color32 = c(0x4a4a4a);
pub const EMPTY: Color32 = c(0x191816);
pub const INSET: Color32 = c(0x161513);
pub const TEXT: Color32 = c(0xfefefe);
pub const DIM: Color32 = c(0x9a9a9a);
pub const FAINT: Color32 = c(0x6a6a6a);
pub const TEAL: Color32 = c(0x295244);
pub const GROUP: Color32 = c(0x2c3d36);
pub const GROUP_ROW: Color32 = c(0x1c2623);
pub const AUDIO: Color32 = c(0x905372);
pub const VIDEO: Color32 = c(0x49917a);
pub const RED: Color32 = c(0xe5533f);
pub const YELLOW: Color32 = c(0xf0c040);
pub const BLACK: Color32 = Color32::BLACK;

pub const MINT: Color32 = c(0x81fed2);
static MAIN: AtomicU32 = AtomicU32::new(0x81fed2);

/// The main colour, a preference.
pub fn accent() -> Color32 {
    c(MAIN.load(Ordering::Relaxed))
}

pub fn set_accent(col: Color32) {
    MAIN.store(u32::from_be_bytes([0, col.r(), col.g(), col.b()]), Ordering::Relaxed);
}

pub fn style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for (name, data) in [("inter", &include_bytes!("../../assets/fonts/Inter-Regular.ttf")[..]), ("inter-medium", &include_bytes!("../../assets/fonts/Inter-Medium.ttf")[..])] {
        fonts.font_data.insert(name.into(), egui::FontData::from_static(data).into());
    }
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "inter".into());
    let mut names = vec!["inter-medium".to_string()];
    names.extend(fonts.families[&FontFamily::Proportional].iter().cloned());
    fonts.families.insert(FontFamily::Name("medium".into()), names);
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.options_mut(|o| o.zoom_with_keyboard = false); // the size is a preference
    ctx.all_styles_mut(|s| {
        s.visuals.panel_fill = BG;
        s.visuals.window_fill = PANEL;
        s.visuals.popup_shadow.color = Color32::from_black_alpha(150);
        s.visuals.override_text_color = Some(TEXT);
        s.visuals.selection.bg_fill = TEAL;
        s.visuals.text_edit_bg_color = Some(INSET);
        let w = &mut s.visuals.widgets;
        [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open].into_iter().for_each(|w| w.corner_radius = CornerRadius::ZERO);
        s.interaction.selectable_labels = false;
        s.spacing.menu_margin = egui::Margin::same(3);
        s.spacing.item_spacing = vec2(4.0, 1.0);
        s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(12.0));
        s.text_styles.insert(egui::TextStyle::Heading, medium(13.0));
        s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(12.0));
    });
}

pub fn font(size: f32) -> FontId {
    FontId::proportional(size)
}
pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

pub fn fill(ui: &Ui, r: Rect, col: Color32) {
    ui.painter().rect_filled(r, CornerRadius::ZERO, col);
}

pub fn frame(ui: &Ui, r: Rect, width: f32, col: Color32) {
    ui.painter().rect_stroke(r, CornerRadius::ZERO, Stroke::new(width, col), StrokeKind::Inside);
}

/// Text on one line, cut off with an ellipsis where it doesn't fit.
pub fn label(ui: &Ui, r: Rect, text: &str, f: FontId, col: Color32, align: Align2) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), f, col);
    let pad = if r.width() < 40.0 { 0.0 } else { 5.0 };
    job.wrap = egui::text::TextWrapping::truncate_at_width(r.width() - 2.0 * pad);
    let g = ui.painter().layout_job(job);
    let at = align.align_size_within_rect(g.size(), r.shrink2(vec2(pad, 0.0)));
    ui.painter().galley(at.min, g, col);
}

/// Colour `a` with a part `k` of colour `b`.
pub fn mix(a: Color32, b: Color32, k: f32) -> Color32 {
    a.lerp_to_gamma(b, k)
}

/// A colour written as "#rrggbb".
pub fn hex(s: &str) -> Option<Color32> {
    u32::from_str_radix(s.strip_prefix('#')?, 16).ok().map(c)
}

/// What is on a button. The signs are drawn, so they sit exactly in the middle at any size.
#[derive(Clone, Copy)]
pub enum Face<'a> {
    Text(&'a str),
    Cross,
    Back,
    Forward,
    Pause,
    Stop,
    First,
    Last,
    Pull,
    Push,
    Undo,
    Redo,
    Up,
    Down,
    Lines,
    Wave,
}

pub fn sign(ui: &Ui, r: Rect, face: Face, k: f32, col: Color32) {
    let (m, p) = (r.center(), ui.painter());
    let tri = |x: f32, dir: f32| {
        let at = m + vec2(x, 0.0);
        p.add(Shape::convex_polygon(vec![at + vec2(-k * 0.8 * dir, -k), at + vec2(k * dir, 0.0), at + vec2(-k * 0.8 * dir, k)], col, Stroke::NONE));
    };
    let bar = |x: f32, w: f32, h: f32| fill(ui, Rect::from_center_size(m + vec2(x, 0.0), vec2(w, h)), col);
    let s = Stroke::new((k * 0.3).clamp(1.2, 1.8), col);
    let turn = |dir: f32| {
        let arc: Vec<Pos2> = (0..=16).map(|i| (i as f32 / 16.0 * 1.25 - 1.0) * std::f32::consts::PI).map(|a| m + vec2(a.cos() * k * dir, a.sin() * k + k * 0.3)).collect();
        let tip = arc[0];
        p.line(arc, s);
        p.line(vec![tip + vec2(-k * 0.6, -k * 0.5), tip + vec2(0.0, k * 0.2), tip + vec2(k * 0.6, -k * 0.5)], s);
    };
    let upright = |dir: f32| {
        p.add(Shape::convex_polygon(vec![m + vec2(-k, k * 0.7 * dir), m + vec2(0.0, -k * 0.8 * dir), m + vec2(k, k * 0.7 * dir)], col, Stroke::NONE));
    };
    let arrow = |dir: f32| {
        bar(-k * 1.1 * -dir, 1.6, k * 1.7);
        p.line_segment([m + vec2(-k * dir, 0.0), m + vec2(k * 0.7 * dir, 0.0)], s);
        p.line(vec![m + vec2(k * 0.1 * dir, -k * 0.6), m + vec2(k * 0.7 * dir, 0.0), m + vec2(k * 0.1 * dir, k * 0.6)], s);
    };
    match face {
        Face::Text(t) => label(ui, r, t, medium(k * 2.4), col, Align2::CENTER_CENTER),
        Face::Cross => {
            p.line_segment([m - vec2(k, k), m + vec2(k, k)], s);
            p.line_segment([m - vec2(k, -k), m + vec2(k, -k)], s);
        }
        Face::Back => tri(0.0, -1.0),
        Face::Forward => tri(0.0, 1.0),
        Face::Pause => [-0.55, 0.55].into_iter().for_each(|x| bar(x * k, k * 0.6, k * 2.0)),
        Face::Stop => bar(0.0, k * 1.8, k * 1.8),
        Face::First => {
            bar(-k * 1.4, 1.6, k * 2.0);
            tri(0.0, -1.0);
        }
        Face::Last => {
            tri(0.0, 1.0);
            bar(k * 1.4, 1.6, k * 2.0);
        }
        Face::Pull => arrow(-1.0),
        Face::Push => arrow(1.0),
        Face::Undo => turn(1.0),
        Face::Redo => turn(-1.0),
        Face::Up => upright(1.0),
        Face::Down => upright(-1.0),
        Face::Lines => [-0.8, 0.0, 0.8].into_iter().for_each(|y| fill(ui, Rect::from_center_size(m + vec2(0.0, y * k), vec2(k * 2.2, 1.3)), col)),
        Face::Wave => {
            p.line((0..=16).map(|i| i as f32 / 8.0 - 1.0).map(|x| m + vec2(x * k * 1.5, -(x * std::f32::consts::PI).sin() * k * 0.7)).collect(), s);
        }
    }
}

/// Something of egui's own in a place of our choosing.
pub fn inside<R>(ui: &mut Ui, r: Rect, f: impl FnOnce(&mut Ui) -> R) -> R {
    f(&mut ui.new_child(egui::UiBuilder::new().max_rect(r)))
}

/// Put the cursor in a text field with everything in it selected.
pub fn select_all(ui: &Ui, id: Id, text: &str) {
    ui.memory_mut(|m| m.request_focus(id));
    let mut at = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
    at.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()))));
    at.store(ui.ctx(), id);
}

/// Something of this kind is dragged over `r`, or let go there: then it is returned.
pub fn dropped<P: std::any::Any + Send + Sync>(ui: &Ui, r: Rect, fits: impl Fn(&P) -> bool) -> Option<std::sync::Arc<P>> {
    let over = egui::DragAndDrop::payload::<P>(ui.ctx()).filter(|p| fits(p))?;
    if !ui.rect_contains_pointer(r) {
        return None;
    }
    frame(ui, r.intersect(ui.clip_rect()), 2.0, accent());
    ui.input(|i| i.pointer.any_released()).then(|| {
        egui::DragAndDrop::clear_payload(ui.ctx());
        over
    })
}

/// How a button looks.
#[derive(Clone, Copy)]
pub struct Look {
    pub size: f32,
    pub bg: Color32,
    pub fg: Color32,
    /// The colour while it is switched on.
    pub on: Option<Color32>,
    pub hover: Color32,
}

impl Look {
    pub fn new(size: f32) -> Self {
        Look { size, bg: CELL, fg: TEXT, on: None, hover: HOVER }
    }
    pub fn on(self, on: bool, col: Color32) -> Self {
        Look { on: on.then_some(col), ..self }
    }
    pub fn bg(self, bg: Color32) -> Self {
        Look { bg, ..self }
    }
    pub fn eject(self) -> Self {
        Look { hover: RED, ..self }
    }
}

/// The mouse button went down on it just now. Clips and faders answer to this, not to the release.
pub fn pressed(ui: &Ui, res: &Response) -> bool {
    res.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed())
}

/// How a fader looks.
#[derive(Clone, Copy)]
pub struct Fader<'a> {
    pub min: f64,
    pub max: f64,
    /// Where a double click takes it.
    pub rest: f64,
    pub upright: bool,
    pub fill: Color32,
    pub handle: Color32,
    pub label: &'a str,
}

pub const ACROSS: Fader = Fader { min: 0.0, max: 1.0, rest: 1.0, upright: false, fill: TEAL, handle: Color32::PLACEHOLDER, label: "" };

impl Cx<'_> {
    /// A part of the window that answers to the mouse. `name` is what it does, in the words of the shortcuts
    /// ("layer:0:bypass"), so shortcuts can be learned by clicking it and tests can find it.
    pub fn area(&self, ui: &Ui, name: &str, r: Rect, sense: Sense) -> Response {
        let seen = r.intersect(ui.clip_rect());
        self.targets.borrow_mut().insert(name.into(), seen);
        // while shortcuts are edited a click picks the control instead of using it
        if let Some(t) = super::learn::target(self.s, name) {
            let res = ui.interact(r, Id::unique(name), Sense::hover());
            if ui.interact(r, Id::unique((name, "learn")), Sense::click()).clicked() {
                let t = t.clone();
                self.act(move |s| s.learn_target(&t));
            }
            self.marks.borrow_mut().push((t, seen, name.ends_with(":name")));
            return res;
        }
        ui.interact(r, Id::unique(name), sense)
    }

    pub fn button_response(&self, ui: &Ui, name: &str, r: Rect, face: Face, look: Look, tip: &str) -> Response {
        let res = self.area(ui, name, r, Sense::click());
        let (bg, fg) = match look.on {
            Some(col) => (col, BLACK),
            None if res.is_pointer_button_down_on() => (accent(), BLACK),
            None if res.hovered() => (look.hover, if look.hover == RED { BLACK } else { TEXT }),
            None => (look.bg, look.fg),
        };
        fill(ui, r, bg);
        sign(ui, r, face, look.size, fg);
        if tip.is_empty() { res } else { res.on_hover_text(tip) }
    }

    pub fn button(&self, ui: &Ui, name: &str, r: Rect, face: Face, look: Look, tip: &str) -> bool {
        self.button_response(ui, name, r, face, look, tip).clicked()
    }

    /// A fader set by pressing or dragging anywhere on it. One press and drag is one step to undo.
    pub fn fader(&self, ui: &Ui, name: &str, r: Rect, value: f64, look: Fader, tip: &str, set: impl Fn(&mut Session, f64) + 'static) -> Response {
        let res = self.area(ui, name, r, Sense::click_and_drag()).on_hover_cursor(if look.upright { CursorIcon::ResizeVertical } else { CursorIcon::ResizeHorizontal });
        if pressed(ui, &res) {
            self.edit(|_| ());
        }
        let span = look.max - look.min;
        if res.double_clicked() {
            self.act(move |s| set(s, look.rest));
        } else if let Some(p) = res.interact_pointer_pos().filter(|_| res.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down())) {
            let k = if look.upright { (r.bottom() - p.y) / r.height() } else { (p.x - r.left()) / r.width() };
            self.act(move |s| set(s, look.min + span * f64::from(k.clamp(0.0, 1.0))));
        }
        let k = (((value - look.min) / span) as f32).clamp(0.0, 1.0);
        fill(ui, r, if look.upright { CELL } else { INSET });
        if look.upright {
            fill(ui, Rect::from_min_max(pos2(r.left(), r.bottom() - r.height() * k), r.max), look.fill);
            label(ui, rect(r.left(), r.top() + 2.0, r.width(), 14.0), look.label, font(11.0), TEXT, Align2::CENTER_CENTER);
        } else {
            let x = r.left() + r.width() * k;
            fill(ui, Rect::from_min_max(r.min, pos2(x, r.bottom())), look.fill);
            fill(ui, rect((x - 3.0).max(r.left()), r.top(), 3.0, r.height()), if look.handle == Color32::PLACEHOLDER { accent() } else { look.handle });
            label(ui, r, look.label, font(11.0), TEXT, Align2::CENTER_CENTER);
        }
        if tip.is_empty() { res } else { res.on_hover_text(tip) }
    }

    /// A number that can be typed after a click. Enter or a click elsewhere takes it, Escape leaves it as it was.
    #[allow(clippy::too_many_arguments)]
    pub fn field(&self, ui: &mut Ui, name: &str, r: Rect, value: f64, shown: &str, f: FontId, bg: Color32, tip: &str, set: impl FnOnce(&mut Session, f64) + 'static) -> Response {
        let id = Id::unique((name, "typed"));
        // what is typed so far, and whether the field has only just opened
        let typed = ui.data(|d| d.get_temp::<(String, bool)>(id));
        let Some((mut text, first)) = typed else {
            let res = self.area(ui, name, r, Sense::click()).on_hover_cursor(CursorIcon::Text);
            fill(ui, r, if res.hovered() { mix(bg, HOVER, 0.6) } else { bg });
            label(ui, r, shown, f, TEXT, Align2::LEFT_CENTER);
            if res.clicked() {
                ui.data_mut(|d| d.insert_temp(id, (format!("{}", (value * 1000.0).round() / 1000.0), true)));
            }
            return if tip.is_empty() { res } else { res.on_hover_text(tip) };
        };
        self.targets.borrow_mut().insert(name.into(), r.intersect(ui.clip_rect()));
        let res = inside(ui, r, |ui| ui.add_sized(r.size(), egui::TextEdit::singleline(&mut text).id(id).font(f).margin(vec2(4.0, 2.0))));
        if first {
            select_all(ui, id, &text);
        } else if !ui.memory(|m| m.has_focus(id)) {
            ui.data_mut(|d| d.remove_temp::<(String, bool)>(id));
            // "174,5" and "50 %" count too
            let number = text.trim().trim_end_matches(|c: char| !c.is_ascii_digit()).replace(',', ".").parse::<f64>();
            if let (false, Ok(v)) = (ui.input(|i| i.key_pressed(egui::Key::Escape)), number) {
                self.edit(move |s| set(s, v));
            }
            return res;
        }
        ui.data_mut(|d| d.insert_temp(id, (text, false)));
        res
    }

    /// A choice from a list: the number of the one that was picked.
    #[allow(clippy::too_many_arguments)]
    pub fn choose(&self, ui: &Ui, name: &str, r: Rect, list: &[&str], now: &str, size: f32, tip: &str) -> Option<usize> {
        let res = self.area(ui, name, r, Sense::click());
        fill(ui, r, if res.hovered() { HOVER } else { CELL });
        label(ui, Rect::from_min_max(r.min, pos2(r.right() - 12.0, r.bottom())), now, font(size), TEXT, Align2::LEFT_CENTER);
        let m = pos2(r.right() - 9.0, r.center().y);
        ui.painter().line(vec![m + vec2(-3.0, -1.5), m + vec2(0.0, 1.5), m + vec2(3.0, -1.5)], Stroke::new(1.3, DIM));
        let mut picked = None;
        egui::Popup::menu(&res).show(|ui| {
            egui::ScrollArea::vertical().max_height(480.0).show(ui, |ui| {
                for (i, v) in list.iter().enumerate() {
                    if self.item_wide(ui, r.width().max(130.0), &format!("{name}={v}"), v, "", *v == now, true) {
                        picked = Some(i);
                    }
                }
            });
        });
        if !tip.is_empty() {
            res.on_hover_text(tip);
        }
        picked
    }

    #[allow(clippy::too_many_arguments)]
    pub fn choice(&self, ui: &Ui, name: &str, r: Rect, list: &[&str], now: &str, size: f32, tip: &str, set: impl FnOnce(&mut Session, String) + 'static) {
        if let Some(i) = self.choose(ui, name, r, list, now, size, tip) {
            let v = list[i].to_string();
            self.edit(move |s| set(s, v));
        }
    }

    // ---------- menus ----------
    pub fn item(&self, ui: &mut Ui, text: &str) -> bool {
        self.item_as(ui, text, "", false, true)
    }

    pub fn item_as(&self, ui: &mut Ui, text: &str, key: &str, checked: bool, enabled: bool) -> bool {
        self.item_wide(ui, 230.0, &format!("menu:{text}"), text, key, checked, enabled)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn item_wide(&self, ui: &mut Ui, width: f32, name: &str, text: &str, key: &str, checked: bool, enabled: bool) -> bool {
        let (r, _) = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover());
        let res = self.area(ui, name, r, if enabled { Sense::click() } else { Sense::hover() });
        let over = enabled && res.hovered();
        if over {
            fill(ui, r, accent());
        }
        let col = if over { BLACK } else if enabled { TEXT } else { FAINT };
        if checked {
            let m = pos2(r.left() + 9.0, r.center().y);
            ui.painter().line(vec![m + vec2(-3.5, 0.0), m + vec2(-1.0, 3.0), m + vec2(4.0, -3.5)], Stroke::new(1.6, col));
        }
        label(ui, Rect::from_min_max(pos2(r.left() + 13.0, r.top()), r.max), text, font(12.0), col, Align2::LEFT_CENTER);
        label(ui, r, key, font(12.0), if over { BLACK } else { DIM }, Align2::RIGHT_CENTER);
        let clicked = enabled && res.clicked();
        if clicked {
            ui.close();
        }
        clicked
    }

    pub fn submenu(&self, ui: &mut Ui, text: &str, f: impl FnOnce(&mut Ui)) {
        let r = ui.menu_button(format!("     {text}"), f).response.rect;
        self.targets.borrow_mut().insert(format!("menu:{text}"), r);
    }

    pub fn menu_head(&self, ui: &mut Ui, text: &str) {
        let (r, _) = ui.allocate_exact_size(vec2(230.0, 19.0), Sense::hover());
        label(ui, Rect::from_min_max(pos2(r.left() + 13.0, r.top()), r.max), text, font(11.0), DIM, Align2::LEFT_CENTER);
    }

    pub fn menu_line(&self, ui: &mut Ui) {
        let (r, _) = ui.allocate_exact_size(vec2(230.0, 7.0), Sense::hover());
        fill(ui, rect(r.left() + 2.0, r.center().y, r.width() - 4.0, 1.0), HOVER);
    }
}
