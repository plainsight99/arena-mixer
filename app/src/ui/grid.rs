//! The clip grid: columns across, layers and groups down, and their menus.
use super::*;
use crate::live::thumb_key;
use crate::rules::constants as K;
use crate::rules::model::GroupChoice;
use crate::rules::types::Source;
use egui::{pos2, vec2, Align2, CursorIcon, Sense, UiBuilder};
use serde_json::json;

/// The layer headers, with the black line to their right.
pub const LEFT: f32 = 350.0;
const HEAD: f32 = LEFT - 4.0;
const TOP: f32 = 45.0;
const GROUP_H: f32 = 26.0;
const NAME: f32 = 20.0;
const PLUS: f32 = 28.0;

#[derive(Clone, Copy)]
enum Row {
    Group(usize),
    Layer(usize),
}

struct Sizes {
    column: f32,
    /// The picture of a clip; the name comes below it.
    body: f32,
}

impl Sizes {
    fn new(cx: &Cx, width: f32) -> Self {
        let n = cx.s.comp.columns.len() as f32;
        let column = (((width - LEFT - PLUS) / n).floor().clamp(104.0, 170.0) * cx.s.settings.clip_scale as f32).floor();
        Sizes { column, body: ((column - 1.0) * 9.0 / 16.0).floor() }
    }
    fn row(&self, r: Row) -> f32 {
        match r {
            Row::Group(_) => GROUP_H + 1.0,
            Row::Layer(_) => self.body + NAME + 1.0,
        }
    }
}

/// The highest layer on top; a group gets a strip of its own above its top layer.
fn rows(comp: &Comp) -> Vec<Row> {
    let mut out = Vec::new();
    for l in (0..comp.layers.len()).rev() {
        if let Some(g) = M::group_of(comp, l) {
            if comp.layers.get(l + 1).and_then(|x| x.group.as_ref()) != Some(&g.id) {
                out.extend(comp.groups.iter().position(|x| x.id == g.id).map(Row::Group));
            }
        }
        out.push(Row::Layer(l));
    }
    out
}

pub fn height(cx: &Cx, width: f32) -> f32 {
    let z = Sizes::new(cx, width);
    TOP + rows(&cx.s.comp).into_iter().map(|r| z.row(r)).sum::<f32>()
}

/// Draw inside `r` only.
fn within(ui: &mut Ui, r: Rect, f: impl FnOnce(&mut Ui)) {
    ui.scope_builder(UiBuilder::new().max_rect(r), |ui| {
        ui.set_clip_rect(r.intersect(ui.clip_rect()));
        f(ui);
    });
}

pub fn draw(ui: &mut Ui, cx: &Cx, area: Rect) {
    let z = Sizes::new(cx, area.width());
    let comp = &cx.s.comp;
    let list = rows(comp);
    let cells = Rect::from_min_max(area.min + vec2(LEFT, TOP), area.max);
    let whole = vec2(comp.columns.len() as f32 * z.column + PLUS, list.iter().map(|r| z.row(*r)).sum());
    let most = (whole - cells.size()).max(Vec2::ZERO);
    let at = cx.st.scroll.clamp(Vec2::ZERO, most);
    let wheel = ui.input(|i| i.smooth_scroll_delta);
    if wheel != Vec2::ZERO && ui.rect_contains_pointer(area) && !egui::Popup::is_any_open(ui.ctx()) {
        cx.state(move |_, st| st.scroll = (at - wheel).clamp(Vec2::ZERO, most));
    }

    let top = rect(area.left(), area.top(), HEAD, TOP - 1.0);
    corner(ui, cx, top);
    effects::take(ui, cx, top, &Of::Comp);
    within(ui, Rect::from_min_max(pos2(cells.left(), area.top()), pos2(area.right(), cells.top())), |ui| {
        for c in 0..comp.columns.len() {
            column_head(ui, cx, c, rect(cells.left() - at.x + c as f32 * z.column, area.top(), z.column - 1.0, TOP - 1.0));
        }
        let r = rect(cells.left() - at.x + comp.columns.len() as f32 * z.column, area.top() + 22.0, PLUS - 2.0, 22.0);
        if cx.button(ui, "column:add", r, Face::Text("+"), Look { fg: DIM, ..Look::new(6.0).bg(BG) }, "Add column") {
            cx.edit(|s| {
                let end = s.comp.columns.len();
                M::add_column(&mut s.comp, &mut s.rt, end);
            });
        }
    });
    let mut y = cells.top() - at.y;
    for r in &list {
        let h = z.row(*r) - 1.0;
        let head = rect(area.left(), y, HEAD, h);
        within(ui, Rect::from_min_max(pos2(area.left(), cells.top()), pos2(area.left() + HEAD, area.bottom())), |ui| match r {
            Row::Group(g) => {
                group_head(ui, cx, *g, head);
                effects::take(ui, cx, head, &Of::Group(comp.groups[*g].id.clone()));
            }
            Row::Layer(l) => {
                layer_head(ui, cx, *l, head, z.body);
                effects::take(ui, cx, head, &Of::Layer(comp.layers[*l].id.clone()));
            }
        });
        within(ui, cells, |ui| {
            for c in 0..comp.columns.len() {
                let at = rect(cells.left() - at.x + c as f32 * z.column, y, z.column - 1.0, h);
                match r {
                    Row::Group(g) => group_column(ui, cx, *g, c, at),
                    Row::Layer(l) => {
                        cell(ui, cx, *l, c, at, z.body);
                        if let Some(clip) = M::clip_at(comp, comp.deck, *l, c) {
                            effects::take(ui, cx, at, &Of::Clip(clip.id.clone()));
                        }
                        browser::take(ui, cx, at, *l, c);
                    }
                }
            }
        });
        y += h + 1.0;
    }
    // where the grid is, when it doesn't fit
    let (seen, bar) = (cells.size() / whole, mix(BG, TEXT, 0.35));
    if most.x > 0.0 {
        fill(ui, rect(cells.left() + at.x * seen.x, area.bottom() - 3.0, cells.width() * seen.x, 3.0), bar);
    }
    if most.y > 0.0 {
        fill(ui, rect(area.right() - 4.0, cells.top() + at.y * seen.y, 4.0, cells.height() * seen.y), bar);
    }
}

/// The name of what is being dragged, at the pointer.
pub fn dragged(ui: &Ui, cx: &Cx) {
    let (ctx, comp) = (ui.ctx(), &cx.s.comp);
    let in_grid = egui::DragAndDrop::payload::<Drag>(ctx).map(|what| match *what {
        Drag::Clip(d, l, c) => M::clip_at(comp, d, l, c).map(|c| c.name.clone()).unwrap_or_default(),
        Drag::Layer(l) => M::layer_name(comp, l),
    });
    let name = in_grid
        .or_else(|| Some(egui::DragAndDrop::payload::<Clip>(ctx)?.name.clone()))
        .or_else(|| Some(egui::DragAndDrop::payload::<browser::File>(ctx)?.0.file_name()?.to_string_lossy().into()))
        .or_else(|| Some(egui::DragAndDrop::payload::<effects::NewEffect>(ctx)?.0.into()))
        .or_else(|| Some(egui::DragAndDrop::payload::<effects::MoveEffect>(ctx)?.name.clone()))
        .or_else(|| Some(egui::DragAndDrop::payload::<rows::Param>(ctx)?.label.clone()));
    let Some(name) = name else { return };
    let Some(p) = ui.input(|i| i.pointer.latest_pos()) else { return };
    let top = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("dragged")));
    let g = top.layout_no_wrap(name, font(12.0), BLACK);
    let r = Rect::from_min_size(p + vec2(12.0, 8.0), g.size() + vec2(12.0, 6.0));
    top.rect_filled(r, 2.0, accent());
    top.galley(r.min + vec2(6.0, 3.0), g, BLACK);
}

/// The composition: X, B, master and speed.
fn corner(ui: &mut Ui, cx: &Cx, r: Rect) {
    let comp = &cx.s.comp;
    let name = rect(r.left(), r.top(), r.width(), 22.0);
    let res = cx.area(ui, "comp:select", name, Sense::click()).on_hover_text("Show the composition in the preview and in the panel.");
    let on = cx.s.sel == Selection::Comp;
    fill(ui, name, if on { accent() } else if res.hovered() { CELL } else { PANEL });
    label(ui, name, "Composition", medium(12.0), if on { BLACK } else { TEXT }, Align2::LEFT_CENTER);
    if res.clicked() {
        cx.state(|s, st| {
            select(s, st, Selection::Comp);
        });
    }
    let y = r.top() + 23.0;
    fill(ui, rect(r.left(), y, r.width(), 21.0), EMPTY);
    if cx.button(ui, "comp:clear", rect(r.left(), y, 51.0, 21.0), Face::Cross, Look::new(3.5).eject(), "Clear all layers: eject every clip.") {
        cx.act(|s| (0..s.comp.layers.len()).for_each(|l| M::clear_layer(&s.comp, &mut s.rt, l)));
    }
    if cx.button(ui, "comp:bypass", rect(r.left() + 52.0, y, 51.0, 21.0), Face::Text("B"), Look::new(5.0).on(comp.bypass, RED), "Bypass: all output goes black.") {
        cx.edit(|s| s.comp.bypass = !s.comp.bypass);
    }
    let low = comp.master < 1.0;
    let x = r.left() + 104.0;
    label(ui, rect(x, y, 20.0, 21.0), "M", font(12.0), if low { RED } else { DIM }, Align2::CENTER_CENTER);
    cx.fader(ui, "comp:master", rect(x + 20.0, y + 2.0, 108.0, 17.0), cx.now("comp", "master", comp.master), Fader { handle: if low { RED } else { accent() }, ..ACROSS }, "Master: fade all output to black. Red when it isn't at 100 %.", |s, v| s.comp.master = v);
    label(ui, rect(x + 130.0, y, 20.0, 21.0), "S", font(12.0), DIM, Align2::CENTER_CENTER);
    cx.fader(ui, "comp:speed", rect(x + 150.0, y + 2.0, r.width() - 256.0, 17.0), cx.now("comp", "speed", comp.speed), Fader { max: K::MASTER_SPEED_MAX, ..ACROSS }, "Speed of all playing clips. Clips synced to the BPM follow the beat instead.", |s, v| s.comp.speed = v);
}

fn column_head(ui: &mut Ui, cx: &Cx, c: usize, r: Rect) {
    let comp = &cx.s.comp;
    let any = (0..comp.layers.len()).any(|l| M::clip_at(comp, comp.deck, l, c).is_some());
    let res = cx.area(ui, &format!("column:{c}"), r, Sense::click());
    let (top, name) = (rect(r.left(), r.top(), r.width(), 22.0), rect(r.left(), r.top() + 23.0, r.width(), 21.0));
    fill(ui, top, if res.hovered() { CELL } else { mix(BG, PANEL, 0.9) });
    sign(ui, top, if any { Face::Forward } else { Face::Stop }, 4.0, if any { TEXT } else { DIM });
    let on = M::current_column(comp, &cx.s.rt) == Some(c);
    fill(ui, name, if on { accent() } else if res.hovered() { HOVER } else { CELL });
    label(ui, name, &comp.columns[c].name, font(12.0), if on { BLACK } else { TEXT }, Align2::CENTER_CENTER);
    if pressed(ui, &res) {
        cx.act(move |s| M::trigger_column(&s.comp, &mut s.rt, c));
    }
    res.context_menu(|ui| {
        if cx.item(ui, "Trigger column") {
            cx.act(move |s| M::trigger_column(&s.comp, &mut s.rt, c));
        }
        let clips: Vec<&Clip> = (0..comp.layers.len()).filter_map(|l| M::clip_at(comp, comp.deck, l, c)).collect();
        start::menu(ui, cx, "Start column at a set time…", &clips);
        if cx.item(ui, "Rename…") {
            cx.rename("Column name", &comp.columns[c].name, move |s, v| s.comp.columns[c].name = v);
        }
        cx.menu_line(ui);
        if cx.item(ui, "Insert column before") {
            cx.edit(move |s| M::add_column(&mut s.comp, &mut s.rt, c));
        }
        if cx.item(ui, "Insert column after") {
            cx.edit(move |s| M::add_column(&mut s.comp, &mut s.rt, c + 1));
        }
        if cx.item(ui, "Clear column") {
            cx.edit(move |s| (0..s.comp.layers.len()).for_each(|l| put(s, l, c, None)));
        }
        if cx.item_as(ui, "Remove column", "", false, comp.columns.len() > 1) {
            cx.edit(move |s| M::remove_column(&mut s.comp, &mut s.rt, c));
        }
    });
}

/// Off, or the other bus.
fn bus(now: &mut Option<String>, to: &str) {
    *now = if now.as_deref() == Some(to) { None } else { Some(to.into()) };
}

// ---------- groups ----------
fn group_head(ui: &mut Ui, cx: &Cx, gi: usize, r: Rect) {
    let g = &cx.s.comp.groups[gi];
    let id = g.id.clone();
    let on = cx.s.sel == Selection::Group(id.clone());
    fill(ui, r, mix(GROUP_ROW, GROUP, 0.4));
    fill(ui, rect(r.left(), r.top(), 4.0, r.height() + 1.0), accent());
    let mut x = r.left() + 4.0;
    let mut next = |w: f32| {
        let at = rect(x, r.top(), w, r.height());
        x += w + 1.0;
        at
    };
    let name = |what: &str| format!("group:{gi}:{what}");
    let look = Look::new(4.6);
    if cx.button(ui, &name("clear"), next(26.0), Face::Cross, look.eject(), "Eject the clips of this group.") {
        let id = id.clone();
        cx.act(move |s| M::clear_group(&s.comp, &mut s.rt, &id));
    }
    if cx.button(ui, &name("bypass"), next(26.0), Face::Text("B"), look.on(g.bypass, RED), "Bypass: hide the whole group.") {
        cx.edit(move |s| s.comp.groups[gi].bypass = !s.comp.groups[gi].bypass);
    }
    if cx.button(ui, &name("solo"), next(26.0), Face::Text("S"), look.on(g.solo, accent()), "Solo: show only this group.") {
        cx.edit(move |s| s.comp.groups[gi].solo = !s.comp.groups[gi].solo);
    }
    let title = next(HEAD - 4.0 - 3.0 * 27.0 - 70.0 - 57.0 - 2.0 * 27.0 - 1.0);
    let res = cx.area(ui, &name("select"), title, Sense::click()).on_hover_text("Click to select and preview the group, double-click to rename it.");
    fill(ui, title, if on { accent() } else if res.hovered() { HOVER } else { GROUP });
    label(ui, title, &format!("{}{}", g.name, if g.locked { "  (locked)" } else { "" }), font(12.0), if on { BLACK } else { TEXT }, Align2::LEFT_CENTER);
    let rename = |cx: &Cx| cx.rename("Group name", &g.name, move |s, v| s.comp.groups[gi].name = v);
    if res.clicked() {
        let id = id.clone();
        cx.state(move |s, st| {
            select(s, st, Selection::Group(id));
        });
    }
    if res.double_clicked() {
        rename(cx);
    }
    cx.choice(ui, &name("blend"), next(69.0), K::BLENDS, &g.blend, 11.5, "Blend mode of the group", move |s, v| s.comp.groups[gi].blend = v);
    let fader = next(56.0);
    fill(ui, fader, EMPTY);
    cx.fader(ui, &name("master"), fader.shrink2(vec2(3.0, 4.0)), cx.now(&g.id, "master", g.master), ACROSS, "Group master: fade the whole group.", move |s, v| s.comp.groups[gi].master = v);
    for b in ["A", "B"] {
        if cx.button(ui, &name(&format!("bus{b}")), next(26.0), Face::Text(b), look.on(g.bus.as_deref() == Some(b), accent()), &format!("Crossfader bus {b}")) {
            cx.edit(move |s| bus(&mut s.comp.groups[gi].bus, b));
        }
    }
    let res = res.union(cx.area(ui, &name("menu"), rect(r.left(), r.top(), 4.0, r.height()), Sense::click()));
    res.context_menu(|ui| {
        cx.menu_head(ui, &g.name);
        if cx.item(ui, "Rename…") {
            rename(cx);
        }
        if cx.item_as(ui, "Lock content", "", g.locked, true) {
            cx.edit(move |s| s.comp.groups[gi].locked = !s.comp.groups[gi].locked);
        }
        if cx.item_as(ui, "Ignore column trigger", "", g.ignore_column_trigger, true) {
            cx.edit(move |s| s.comp.groups[gi].ignore_column_trigger = !s.comp.groups[gi].ignore_column_trigger);
        }
        cx.menu_line(ui);
        if cx.item(ui, "Ungroup (keep the layers)") {
            let id = id.clone();
            cx.edit(move |s| M::ungroup(&mut s.comp, &mut s.rt, &id));
        }
    });
}

fn group_column(ui: &mut Ui, cx: &Cx, gi: usize, c: usize, r: Rect) {
    let comp = &cx.s.comp;
    let id = comp.groups[gi].id.clone();
    let res = cx.area(ui, &format!("group:{gi}:column:{c}"), r, Sense::click()).on_hover_text("Start this column in the group only.");
    fill(ui, r, if res.hovered() { GROUP } else { GROUP_ROW });
    if M::group_members(comp, &id).into_iter().any(|l| M::clip_at(comp, comp.deck, l, c).is_some()) {
        sign(ui, r, Face::Forward, 3.6, accent());
    }
    if pressed(ui, &res) {
        cx.act(move |s| M::trigger_group_column(&s.comp, &mut s.rt, &id, c));
    }
}

// ---------- layers ----------
fn layer_head(ui: &mut Ui, cx: &Cx, li: usize, r: Rect, body: f32) {
    let comp = &cx.s.comp;
    let lay = &comp.layers[li];
    let name = |what: &str| format!("layer:{li}:{what}");
    fill(ui, r, EMPTY);
    let mut x = r.left();
    if lay.group.is_some() {
        fill(ui, rect(r.left(), r.top(), 4.0, r.height() + 1.0), accent());
        x += 4.0;
    }
    let y = r.top();
    if cx.button(ui, &name("clear"), rect(x, y, 48.0, body), Face::Cross, Look::new(6.0).eject(), "Eject the clip this layer plays.") {
        cx.act(move |s| M::clear_layer(&s.comp, &mut s.rt, li));
    }
    if cx.button(ui, &name("bypass"), rect(x + 49.0, y, 48.0, body - 23.0), Face::Text("B"), Look::new(6.0).on(lay.bypass, RED), "Bypass: hide this layer.") {
        cx.edit(move |s| s.comp.layers[li].bypass = !s.comp.layers[li].bypass);
    }
    if cx.button(ui, &name("solo"), rect(x + 98.0, y, 48.0, body - 23.0), Face::Text("S"), Look::new(6.0).on(lay.solo, accent()), "Solo: show only this layer.") {
        cx.edit(move |s| s.comp.layers[li].solo = !s.comp.layers[li].solo);
    }
    cx.choice(ui, &name("blend"), rect(x + 49.0, y + body - 22.0, 97.0, 22.0), K::BLENDS, &lay.blend, 12.0, "Blend mode of the layer", move |s, v| s.comp.layers[li].blend = v);
    let v = |i: f32| rect(x + 147.0 + i * 25.0, y, 24.0, body);
    let up = |label, fill| Fader { upright: true, fill, label, ..ACROSS };
    cx.fader(ui, &name("master"), v(0.0), cx.now(&lay.id, "master", lay.master), up("M", FAINT), "Layer master: fades picture and sound together.", move |s, v| s.comp.layers[li].master = v);
    cx.fader(ui, &name("volume"), v(1.0), lay.volume, up("A", AUDIO), "Volume of the layer.", move |s, v| s.comp.layers[li].volume = v);
    cx.fader(ui, &name("opacity"), v(2.0), cx.now(&lay.id, "opacity", lay.opacity), up("V", VIDEO), "Opacity of the layer.", move |s, v| s.comp.layers[li].opacity = v);
    side(ui, cx, li, Rect::from_min_max(pos2(x + 222.0, y), pos2(r.right(), y + body)));

    // below: name, crossfader buses
    let y = y + body + 1.0;
    let title = rect(x, y, 146.0, NAME - 1.0);
    let res = cx.area(ui, &name("select"), title, Sense::click_and_drag()).on_hover_text("Click to select and preview the layer, double-click to rename it, drag it to change the order.");
    let on = cx.s.sel == Selection::Layer(li);
    fill(ui, title, if on { accent() } else if res.hovered() { HOVER } else { CELL });
    label(ui, title, &M::layer_name(comp, li), font(12.0), if on { BLACK } else { TEXT }, Align2::LEFT_CENTER);
    res.dnd_set_drag_payload(Drag::Layer(li));
    let rename = |cx: &Cx| cx.rename("Layer name", &lay.name, move |s, v| s.comp.layers[li].name = v);
    if res.clicked() {
        cx.state(move |s, st| {
            select(s, st, Selection::Layer(li));
        });
    }
    if res.double_clicked() {
        rename(cx);
    }
    for (i, b) in ["A", "B"].into_iter().enumerate() {
        if cx.button(ui, &name(&format!("bus{b}")), rect(x + 147.0 + i as f32 * 25.0, y, 24.0, NAME - 1.0), Face::Text(b), Look::new(4.6).on(lay.bus.as_deref() == Some(b), accent()), &format!("Crossfader bus {b}")) {
            cx.edit(move |s| bus(&mut s.comp.layers[li].bus, b));
        }
    }
    let rest = Rect::from_min_max(pos2(x + 197.0, y), pos2(r.right(), y + NAME - 1.0));
    let more = cx.area(ui, &name("clipselect"), rest, Sense::click());
    fill(ui, rest, CELL);
    let mut notes = Vec::new();
    if !matches!(&*lay.mask, "" | "Disabled") {
        notes.push(format!("Mask: {}", lay.mask));
    }
    if lay.locked {
        notes.push("locked".into());
    }
    if lay.ignore_column_trigger {
        notes.push("no column".into());
    }
    label(ui, rest, &notes.join(" · "), font(11.0), DIM, Align2::RIGHT_CENTER);

    // a layer dropped here takes this place, and joins this layer's group or leaves its own
    if let Some(Drag::Layer(from)) = dropped(ui, r, |d| matches!(*d, Drag::Layer(from) if from != li)).as_deref() {
        let from = *from;
        cx.state(move |s, st| {
            st.remember(s);
            M::drop_layer(&mut s.comp, &mut s.rt, from, li, &s.settings.layers);
            select(s, st, Selection::Layer(li));
        });
    }
    res.union(more).context_menu(|ui| layer_menu(ui, cx, li, rename));
}

/// Beside the faders: what plays, the transition time, the previous and next clip.
fn side(ui: &mut Ui, cx: &Cx, li: usize, r: Rect) {
    let comp = &cx.s.comp;
    let (x, w, tall) = (r.left(), r.width(), r.height() >= 62.0);
    let transport = cx.s.settings.show_layer_transport;
    // a low row has no room for the name, which is below the clip's picture as well; a very low one has three lines
    let line = |i: f32, n: f32| {
        let h = (r.height() + 1.0) / n;
        rect(x, r.top() + i * h, w, h - 1.0)
    };
    let from_below = |y: f32, h: f32| rect(x, r.bottom() - y, w, h);
    let (buttons, bar, fade, arrows) = match (tall, transport) {
        (true, _) => (rect(x, (r.bottom() - 63.0).max(r.top()), w, r.bottom() - 47.0 - (r.bottom() - 63.0).max(r.top())), from_below(46.0, 13.0), Some(from_below(32.0, 13.0)), from_below(18.0, 18.0)),
        (_, false) => (line(0.0, 3.0), line(0.0, 3.0), Some(line(1.0, 3.0)), line(2.0, 3.0)),
        _ if r.height() >= 48.0 => (line(0.0, 4.0), line(1.0, 4.0), Some(line(2.0, 4.0)), line(3.0, 4.0)),
        _ => (line(0.0, 3.0), line(1.0, 3.0), None, line(2.0, 3.0)),
    };
    if let Some((p, clip)) = cx.s.rt.layers.get(li).and_then(|l| l.playing.as_ref()).and_then(|p| Some((p, M::play_clip(comp, p)?))) {
        let file = cx.files.get(clip.source.str("path")).and_then(|f| f.as_ref()).map(|f| f.duration);
        let seconds = M::clip_duration(clip, comp, file);
        if transport {
            layer_transport(ui, cx, li, clip, buttons);
        }
        if tall && (!transport || buttons.top() >= r.top() + 16.0) {
            label(ui, rect(x, r.top(), w, 16.0), &clip.name, font(12.0), TEXT, Align2::LEFT_CENTER);
        }
        // scratch through the playing clip
        let res = cx.area(ui, &format!("layer:{li}:scrub"), bar, Sense::click_and_drag()).on_hover_text("Drag to scratch through the playing clip.");
        if let Some(at) = res.interact_pointer_pos().filter(|_| res.is_pointer_button_down_on()) {
            let pos = f64::from(((at.x - bar.left()) / bar.width()).clamp(0.0, 1.0));
            cx.act(move |s| {
                if let Some(p) = &mut s.rt.layers[li].playing {
                    if let Some(c) = M::play_clip(&s.comp, p) {
                        p.pos = pos.clamp(c.in_point.min(c.out_point), c.out_point);
                    }
                }
            });
        }
        fill(ui, bar, INSET);
        fill(ui, rect(bar.left(), bar.top(), bar.width() * p.pos.clamp(0.0, 1.0) as f32, bar.height()), TEAL);
        label(ui, bar, &format!("{:.1} / {seconds:.1} s", p.pos * seconds), font(10.5), TEXT, Align2::CENTER_CENTER);
    }
    let t = comp.layers[li].transition.duration;
    let text = format!("Fade {t:.1} s");
    if let Some(fade) = fade.filter(|_| cx.s.settings.show_transition) {
        cx.fader(ui, &format!("layer:{li}:transition"), fade, t, Fader { max: K::TRANSITION_MAX, rest: 0.0, fill: HOVER, handle: DIM, label: &text, ..ACROSS }, "Transition time between clips, 0 to 10 seconds.", move |s, v| s.comp.layers[li].transition.duration = (v * 10.0).round() / 10.0);
    }
    let half = (w - 1.0) / 2.0;
    // not the same signs twice
    let (back, on) = if cx.s.settings.show_layer_transport { (Face::First, Face::Last) } else { (Face::Back, Face::Forward) };
    for (i, (what, face, dir, tip)) in [("prev", back, -1, "Play the previous clip."), ("next", on, 1, "Play the next clip.")].into_iter().enumerate() {
        if cx.button(ui, &format!("layer:{li}:{what}"), rect(x + i as f32 * (half + 1.0), arrows.top(), half, arrows.height()), face, Look::new(3.6), tip) {
            cx.act(move |s| M::step_layer_clip(&s.comp, &mut s.rt, li, dir));
        }
    }
}

/// How the playing clip runs: backward, pause, forward, and what happens at its end.
fn layer_transport(ui: &mut Ui, cx: &Cx, li: usize, clip: &Clip, r: Rect) {
    let b = 23.0;
    for (i, (what, face, dir, tip)) in [("backward", Face::Back, -1, "Play the clip backward."), ("pause", Face::Pause, 0, "Pause the clip."), ("forward", Face::Forward, 1, "Play the clip forward.")].into_iter().enumerate() {
        if cx.button(ui, &format!("layer:{li}:{what}"), rect(r.left() + i as f32 * (b + 1.0), r.top(), b, r.height()), face, Look::new(3.6).on(clip.direction.signum() == dir, accent()), tip) {
            let id = clip.id.clone();
            cx.edit(move |s| {
                if let Some(c) = Clip::find(&mut s.comp, &id) {
                    c.direction = dir;
                }
                if let Some(p) = s.rt.layers[li].playing.as_mut().filter(|_| dir != 0) {
                    p.dir = dir;
                }
            });
        }
    }
    let at = K::PLAY_MODES.iter().position(|m| *m == clip.play_mode).unwrap_or(0);
    let short = ["Loop", "Bounce", "Random", "Clear", "Hold"][at];
    if cx.button(ui, &format!("layer:{li}:mode"), Rect::from_min_max(pos2(r.left() + 3.0 * (b + 1.0), r.top()), r.max), Face::Text(short), Look::new(4.4), &format!("Play mode: {}. Click for the next one.", K::PLAY_MODES[at])) {
        let id = clip.id.clone();
        cx.edit(move |s| {
            if let Some(c) = Clip::find(&mut s.comp, &id) {
                c.play_mode = K::PLAY_MODES[(at + 1) % K::PLAY_MODES.len()].into();
            }
        });
    }
}

pub fn layer_menu(ui: &mut Ui, cx: &Cx, li: usize, rename: impl Fn(&Cx)) {
    let comp = &cx.s.comp;
    let lay = &comp.layers[li];
    cx.menu_head(ui, &M::layer_name(comp, li));
    if cx.item(ui, "Rename…") {
        rename(cx);
    }
    if cx.item(ui, "Clear layer") {
        cx.act(move |s| M::clear_layer(&s.comp, &mut s.rt, li));
    }
    if cx.item(ui, "Duplicate") {
        cx.edit(move |s| {
            M::duplicate_layer(&mut s.comp, &mut s.rt, li, &s.settings.layers);
        });
    }
    cx.submenu(ui, "Group", |ui| {
        let join = |to: Option<String>, new: bool| {
            cx.edit(move |s| {
                let id = s.comp.layers[li].id.clone();
                let choice = match &to {
                    _ if new => GroupChoice::New,
                    Some(id) => GroupChoice::Into(id),
                    None => GroupChoice::None,
                };
                M::set_layer_group(&mut s.comp, &mut s.rt, li, choice, &s.settings.layers);
                // the layer may have moved
                s.sel = Selection::Layer(s.comp.layers.iter().position(|l| l.id == id).unwrap_or(li));
            });
        };
        for g in &comp.groups {
            if cx.item_as(ui, &g.name, "", lay.group.as_ref() == Some(&g.id), true) {
                join(Some(g.id.clone()), false);
            }
        }
        if cx.item_as(ui, "None", "", lay.group.is_none(), lay.group.is_some()) {
            join(None, false);
        }
        if cx.item(ui, "New group") {
            join(None, true);
        }
    });
    if cx.item(ui, "Clear clips") {
        cx.edit(move |s| M::clear_layer_clips(&mut s.comp, &mut s.rt, li));
    }
    cx.menu_line(ui);
    if cx.item_as(ui, "Trigger first clip on load", "", lay.trigger_first, true) {
        cx.edit(move |s| s.comp.layers[li].trigger_first = !s.comp.layers[li].trigger_first);
    }
    if cx.item_as(ui, "Lock content", "", lay.locked, true) {
        cx.edit(move |s| s.comp.layers[li].locked = !s.comp.layers[li].locked);
    }
    if cx.item_as(ui, "Ignore column trigger", "", lay.ignore_column_trigger, true) {
        cx.edit(move |s| s.comp.layers[li].ignore_column_trigger = !s.comp.layers[li].ignore_column_trigger);
    }
    if cx.item_as(ui, "Fader start", "", lay.fader_start, true) {
        cx.edit(move |s| s.comp.layers[li].fader_start = !s.comp.layers[li].fader_start);
    }
    cx.menu_head(ui, "Mask mode");
    for m in K::MASK_MODES {
        if cx.item_as(ui, m, "", lay.mask == *m, true) {
            cx.edit(move |s| s.comp.layers[li].mask = (*m).into());
        }
    }
    cx.menu_line(ui);
    if cx.item(ui, "Insert layer above") {
        cx.edit(move |s| M::add_layer(&mut s.comp, &mut s.rt, &s.settings.layers, li + 1));
    }
    if cx.item(ui, "Insert layer below") {
        cx.edit(move |s| M::add_layer(&mut s.comp, &mut s.rt, &s.settings.layers, li));
    }
    if cx.item_as(ui, "Remove layer", "", false, comp.layers.len() > 1) {
        cx.edit(move |s| M::remove_layer(&mut s.comp, &mut s.rt, li));
    }
}

// ---------- clips ----------
fn cell(ui: &mut Ui, cx: &Cx, l: usize, c: usize, r: Rect, body: f32) {
    let (s, comp) = (cx.s, &cx.s.comp);
    let deck = comp.deck;
    let (pic, bar) = (rect(r.left(), r.top(), r.width(), body), rect(r.left(), r.top() + body, r.width(), NAME));
    let clip = M::clip_at(comp, deck, l, c);
    // the picture plays the clip, the name selects and previews it
    let hit = cx.area(ui, &format!("clip:{l}:{c}"), pic, Sense::click_and_drag());
    let hitname = cx.area(ui, &format!("clip:{l}:{c}:name"), bar, Sense::click_and_drag());
    let both = hit.union(hitname.clone());
    let playing = M::playing_layer(&s.rt, deck, l, c).and_then(|at| s.rt.layers[at].playing.as_ref());
    let pending = s.rt.pending.iter().any(|p| (p.deck, p.layer, p.col) == (deck, l, c));

    if let Some(clip) = clip {
        fill(ui, pic, BLACK);
        match clip.source.str("type") {
            kind @ ("audio" | "effect") => {
                fill(ui, pic, EMPTY);
                label(ui, pic, if kind == "audio" { "Sound" } else { "Effect" }, font(12.0), DIM, Align2::CENTER_CENTER);
            }
            _ => {
                if let Some(id) = cx.tex.get(&thumb_key(clip)) {
                    ui.painter().image(*id, pic, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), egui::Color32::WHITE);
                }
            }
        }
        let colour = clip.color.as_deref().and_then(hex);
        let bg = match colour {
            _ if playing.is_some() => accent(),
            _ if pending => YELLOW,
            _ if hitname.hovered() => HOVER,
            Some(k) => mix(CELL, k, 0.35),
            None => CELL,
        };
        fill(ui, bar, bg);
        if let Some(k) = colour {
            fill(ui, rect(bar.left(), bar.bottom() - 3.0, bar.width(), 3.0), k);
        }
        let more = if clip.effects.is_empty() { "" } else { "  fx" };
        label(ui, bar, &format!("{}{more}", clip.name), font(12.0), if playing.is_some() || pending { BLACK } else { TEXT }, Align2::LEFT_CENTER);
        if let Some(p) = playing {
            fill(ui, rect(pic.left(), pic.bottom() - 2.0, pic.width() * p.pos.clamp(0.0, 1.0) as f32, 2.0), accent());
        }
        let badge = |text: &str, right: bool, col| {
            let g = ui.painter().layout_no_wrap(text.into(), medium(9.0), col);
            let size = g.size() + vec2(6.0, 2.0);
            let at = pos2(if right { pic.right() - 3.0 - size.x } else { pic.left() + 3.0 }, pic.top() + 3.0);
            ui.painter().rect_filled(Rect::from_min_size(at, size), 2.0, egui::Color32::from_black_alpha(165));
            ui.painter().galley(at + vec2(3.0, 1.0), g, col);
        };
        let missing = clip.source.is(&["video", "audio", "image", "sequence"]) && cx.files.get(clip.source.str(if clip.source.is(&["sequence"]) { "dir" } else { "path" })).is_some_and(|f| f.is_none());
        match clip.source.str("type") {
            _ if missing => badge("can't play", true, RED),
            "video" => badge("VID", true, TEXT),
            "image" => badge("IMG", true, TEXT),
            "text" => badge("TXT", true, TEXT),
            "sequence" => badge("SEQ", true, TEXT),
            "router" => badge("RTR", true, TEXT),
            "camera" => badge("CAM", true, TEXT),
            _ => {}
        }
        if let Some(at) = start::badge(clip) {
            badge(&at, false, YELLOW);
        } else if M::persistent_at(comp, l, c).is_some() {
            badge(if comp.decks[deck].clips[l][c].is_some() { "P  covers a clip" } else { "P" }, false, accent());
        }
        both.dnd_set_drag_payload(Drag::Clip(deck, l, c));
    } else {
        fill(ui, pic, if both.hovered() { mix(EMPTY, HOVER, 0.3) } else { EMPTY });
        fill(ui, bar, mix(EMPTY, CELL, 0.35));
    }

    if s.sel == Selection::Clip(l, c) || cx.st.multi.contains(&(l, c)) {
        frame(ui, r, 2.0, egui::Color32::WHITE);
    } else if playing.is_some() || both.hovered() {
        frame(ui, r, 1.0, if playing.is_some() { accent() } else { DIM });
    }

    let add = ui.input(|i| i.modifiers.shift || i.modifiers.command);
    if pressed(ui, &hitname) || (pressed(ui, &hit) && add) {
        cx.state(move |s, st| {
            if add {
                if let (true, Selection::Clip(l, c)) = (st.multi.is_empty(), &s.sel) {
                    st.multi.insert((*l, *c));
                }
                if !st.multi.remove(&(l, c)) {
                    st.multi.insert((l, c));
                }
            } else {
                st.multi.clear();
            }
            s.select(Selection::Clip(l, c));
        });
    } else if pressed(ui, &hit) {
        cx.state(move |s, st| {
            st.multi.clear();
            s.sel = Selection::Clip(l, c);
            s.trigger_cell(l, c);
        });
        cx.on_release(move |s| s.release_cell(l, c));
    }

    if let Some(Drag::Clip(d, fl, fc)) = dropped(ui, r, |d| matches!(*d, Drag::Clip(a, b, e) if (a, b, e) != (deck, l, c))).as_deref() {
        let (from, copy) = ((*d, *fl, *fc), ui.input(|i| i.modifiers.alt));
        cx.edit(move |s| {
            M::move_clip(&mut s.comp, from, (l, c), copy);
            M::remap_pending(&s.comp, &mut s.rt);
        });
    }

    // files from the list, or from the Finder
    let here = ui.rect_contains_pointer(r);
    if cx.st.hovering && here {
        frame(ui, r, 2.0, accent());
    }
    let files = match dropped::<browser::File>(ui, r, |_| true) {
        Some(f) => vec![f.0.clone()],
        None if here && !cx.st.dropped.is_empty() => {
            cx.taken.set(true);
            cx.st.dropped.clone()
        }
        None => vec![],
    };
    if !files.is_empty() {
        cx.state(move |s, st| show::load(s, st, files, (l, c)));
    }

    if both.secondary_clicked() {
        cx.state(move |s, st| {
            if !st.multi.contains(&(l, c)) {
                st.multi.clear();
            }
            s.sel = Selection::Clip(l, c);
        });
    }
    both.on_hover_cursor(CursorIcon::Default).context_menu(|ui| match clip {
        Some(clip) => clip_menu(ui, cx, l, c, clip),
        None => {
            if cx.item(ui, "Open files…") {
                cx.state(move |_, st| show::choose_files(st, Some((l, c))));
            }
            if cx.item_as(ui, "Paste", "⌘V", false, cx.st.clipboard.is_some()) {
                cx.state(paste);
            }
            cx.menu_head(ui, "New source");
            for (name, kind) in [("Text Block", "block"), ("Text Animator", "animator")] {
                if cx.item(ui, name) {
                    cx.edit(move |s| {
                        let clip = s.settings.new_clip(super::browser::text_clip(kind));
                        put(s, l, c, Some(clip));
                    });
                }
            }
            for g in K::GENERATORS {
                if cx.item(ui, g) {
                    let hue = K::GENERATORS.iter().position(|x| x == g).unwrap_or(0) as f64 * 0.13 % 1.0;
                    cx.edit(move |s| {
                        let clip = s.settings.new_clip(Clip::new(Source::generator(g, hue), None));
                        put(s, l, c, Some(clip));
                    });
                }
            }
        }
    });
}

/// The menu of a clip. Settings apply to every selected clip.
pub fn clip_menu(ui: &mut Ui, cx: &Cx, l: usize, c: usize, clip: &Clip) {
    let list = cx.slots();
    let each = |f: Box<dyn Fn(&mut Clip)>| {
        let list = cx.slots();
        cx.edit(move |s| {
            for (l, c) in list {
                if let Some(clip) = M::slot_at(&s.comp, s.comp.deck, l, c).and_then(|x| x.get_mut(&mut s.comp)) {
                    f(clip);
                }
            }
        });
    };
    let choice = |ui: &mut Ui, name: &str, options: Vec<&'static str>, now: &str, set: fn(&mut Clip, &str)| {
        cx.submenu(ui, name, |ui| {
            for v in options {
                if cx.item_as(ui, v, "", now == v, true) {
                    each(Box::new(move |c| set(c, v)));
                }
            }
        });
    };
    let or_comp = |list: &[&'static str]| std::iter::once("Composition Determined").chain(list.iter().copied()).collect::<Vec<_>>();
    cx.menu_head(ui, &if list.len() > 1 { format!("{} clips selected", list.len()) } else { clip.name.clone() });
    if cx.item(ui, "Trigger") {
        cx.act(move |s| {
            M::trigger_now(&s.comp, &mut s.rt, l, c);
        });
    }
    let clips: Vec<&Clip> = list.iter().filter_map(|(l, c)| M::clip_at(&cx.s.comp, cx.s.comp.deck, *l, *c)).collect();
    start::menu(ui, cx, "Start at a set time…", &clips);
    let snaps: Vec<&'static str> = K::BEAT_SNAPS.iter().map(|b| b.0).collect();
    choice(ui, "Beat Snap", or_comp(&snaps), &clip.beat_snap, |c, v| c.beat_snap = v.into());
    choice(ui, "Clip Target", or_comp(K::CLIP_TARGETS), if clip.target.is_empty() { "Composition Determined" } else { &clip.target }, |c, v| c.target = v.into());
    choice(ui, "Trigger Style", K::CLIP_TRIGGER_STYLES.to_vec(), &clip.trigger_style, |c, v| c.trigger_style = v.into());
    if cx.item_as(ui, "Fader Start", "", clip.fader_start, true) {
        let on = !clip.fader_start;
        each(Box::new(move |c| c.fader_start = on));
    }
    choice(ui, "Ignore Column Trigger", K::CLIP_COLUMN_TRIGGER.to_vec(), &clip.column_trigger, |c, v| c.column_trigger = v.into());
    choice(ui, "Auto Pilot", K::CLIP_AUTOPILOT_ACTIONS.iter().copied().filter(|a| *a != "Play Specific Clip").collect(), &clip.autopilot_action, |c, v| c.autopilot_action = v.into());
    let picture = !clip.source.is(&["audio"]);
    if cx.item_as(ui, "Strip Audio", "", false, clip.source.is(&["video"]) && !clip.audio.muted || clip.audio.path.is_some()) {
        each(Box::new(|c| {
            c.audio.path = None;
            c.audio.muted |= c.source.is(&["video"]);
        }));
    }
    if cx.item_as(ui, "Strip Video", "", false, picture) {
        let list = cx.slots();
        cx.edit(move |s| {
            for (l, c) in list {
                let Some(clip) = M::slot_at(&s.comp, s.comp.deck, l, c).and_then(|x| x.get_mut(&mut s.comp)) else { continue };
                let own = (clip.source.is(&["video"]) && !clip.audio.muted).then(|| clip.source.str("path").to_string());
                match clip.audio.path.take().or(own) {
                    Some(path) => {
                        clip.source = Source::new(json!({ "type": "audio", "path": path }));
                        clip.effects.clear();
                    }
                    // Arena: without a sound there is nothing left of the clip
                    None if !clip.source.is(&["audio"]) => clear_slot(s, l, c),
                    None => {}
                }
            }
        });
    }
    if picture {
        choice(ui, "Resize", vec!["Fill", "Fit", "Stretch", "Original"], &clip.transform.fit, |c, v| {
            (c.transform.fit, c.transform.scale) = (v.into(), 1.0);
            (c.video.width, c.video.height) = (0.0, 0.0);
        });
        if cx.item(ui, "Snapshot") {
            cx.state(move |s, st| record::clip(s, st, l, c));
        }
        cx.submenu(ui, "Thumbnail", |ui| {
            let pos = M::playing_layer(&cx.s.rt, cx.s.comp.deck, l, c).and_then(|at| cx.s.rt.layers[at].playing.as_ref()).map_or(0.0, |p| p.pos);
            for (name, fx) in [("Update to current frame", false), ("Update with effects", true)] {
                if cx.item(ui, name) {
                    each(Box::new(move |c| c.thumb = Some(json!({ "pos": pos, "fx": fx }))));
                }
            }
            if cx.item(ui, "Load from file…") {
                let ids: Vec<String> = cx.slots().into_iter().filter_map(|(l, c)| Some(M::clip_at(&cx.s.comp, cx.s.comp.deck, l, c)?.id.clone())).collect();
                cx.state(move |_, st| {
                    show::pick(st, show::Pick::Files(crate::files::endings("image")), move |s, st, paths| {
                        let Some(file) = paths.first() else { return };
                        st.remember(s);
                        for id in &ids {
                            if let Some(c) = Clip::find(&mut s.comp, id) {
                                c.thumb = Some(json!({ "file": file }));
                            }
                        }
                    });
                });
            }
            if cx.item_as(ui, "Revert to original", "", false, clip.thumb.is_some()) {
                each(Box::new(|c| c.thumb = None));
            }
        });
    }
    if cx.item_as(ui, "Persistent", "", clip.persistent, true) {
        let on = !clip.persistent;
        cx.edit(move |s| list.into_iter().for_each(|(l, c)| M::set_persistent(&mut s.comp, l, c, on)));
    }
    cx.submenu(ui, "Color", |ui| {
        for (name, v) in K::CLIP_COLORS {
            if cx.item_as(ui, name, "", clip.color.as_deref() == *v, true) {
                each(Box::new(move |c| c.color = v.map(Into::into)));
            }
        }
    });
    if let Some(i) = media::of(clip) {
        cx.menu_line(ui);
        if cx.item(ui, "Show in Finder") {
            media::show_file(cx, &i.path);
        }
        if cx.item(ui, "Replace file…") {
            cx.state(move |_, st| media::replace(st, i));
        }
    }
    cx.menu_line(ui);
    if cx.item_as(ui, "Cut", "⌘X", false, true) {
        cx.state(cut);
    }
    if cx.item_as(ui, "Copy", "⌘C", false, true) {
        cx.state(copy);
    }
    if cx.item_as(ui, "Paste", "⌘V", false, cx.st.clipboard.is_some()) {
        cx.state(paste);
    }
    if cx.item_as(ui, "Paste Effects", "", false, cx.st.clipboard.is_some()) {
        let fx = cx.st.clipboard.as_ref().map(|c| c.effects.clone()).unwrap_or_default();
        each(Box::new(move |c| c.effects = fx.iter().map(|e| crate::rules::types::Effect { id: crate::rules::uid(), ..e.clone() }).collect()));
    }
    if cx.item_as(ui, "Duplicate to next empty", "⌘D", false, true) {
        cx.state(duplicate);
    }
    if cx.item(ui, "Rename…") {
        cx.rename("Clip name", &clip.name, move |s, v| {
            if let Some(clip) = M::slot_at(&s.comp, s.comp.deck, l, c).and_then(|x| x.get_mut(&mut s.comp)) {
                clip.name = v;
            }
        });
    }
    if cx.item_as(ui, "Clear", "⌫", false, true) {
        cx.state(clear_selected);
    }
}
