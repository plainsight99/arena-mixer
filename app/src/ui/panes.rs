//! The title bar, the monitors with the panels beside them, and the status bar.
use super::*;
use egui::{pos2, vec2, Align2, Color32};

pub fn title(ui: &mut Ui, cx: &Cx, r: Rect, fps: f32) {
    let output = cx.st.open.contains("output");
    fill(ui, r, BAR);
    let comp = &cx.s.comp;
    let left = menu::bar(ui, cx, r);
    let b = rect(r.right() - 160.0, r.top() + 4.0, 100.0, 20.0);
    let rec = rect(b.left() - 74.0, b.top(), 70.0, 20.0);
    label(ui, r, &format!("{fps:.0} fps"), font(12.0), DIM, Align2::RIGHT_CENTER);
    let next = start::next(ui, cx, rec.left() - 8.0, r);
    let text = format!("{}{} ({} × {}, {} bpc)", comp.name, if cx.st.dirty { " •" } else { "" }, comp.width, comp.height, comp.bit_depth);
    label(ui, Rect::from_min_max(pos2(left, r.top()), pos2(rec.left() - next, r.bottom())), &text, medium(12.5), mix(BAR, TEXT, 0.75), Align2::CENTER_CENTER);
    let time = record::time(cx.st);
    let text = time.as_ref().map_or("● REC".into(), |t| format!("■ {t}"));
    if cx.button(ui, "record", rec, Face::Text(&text), Look::new(5.0).on(time.is_some(), RED), record::TIP) {
        cx.state(record::toggle);
    }
    let to = if output { Out::Closed } else { Out::Window };
    if cx.button(ui, "output", b, Face::Text(if output { "Close output" } else { "Open output" }), Look::new(5.0).on(output, accent()), "A window with the finished picture. In it, F is full screen.") {
        cx.state(move |_, st| st.out.push(("output".into(), to)));
    }
}

pub fn head(ui: &Ui, r: Rect, text: &str) {
    fill(ui, r, BAR);
    label(ui, r, text, medium(12.5), TEXT, Align2::CENTER_CENTER);
}

/// A picture as large as fits. See-through parts show squares when `squares` is on, black otherwise.
fn picture(ui: &Ui, r: Rect, tex: Option<&TextureId>, shape: Vec2, squares: bool) {
    fill(ui, r, BLACK);
    let k = (r.width() / shape.x).min(r.height() / shape.y);
    let fit = Rect::from_center_size(r.center(), shape * k);
    if squares {
        let p = ui.painter().with_clip_rect(fit.intersect(ui.clip_rect()));
        p.rect_filled(fit, 0.0, Color32::from_gray(28));
        let n = |v: f32| (v / 8.0).ceil() as usize;
        for (y, x) in (0..n(fit.height())).flat_map(|y| (0..n(fit.width())).map(move |x| (y, x))).filter(|(y, x)| (x + y) % 2 == 0) {
            p.rect_filled(Rect::from_min_size(fit.min + vec2(x as f32, y as f32) * 8.0, vec2(8.0, 8.0)), 0.0, Color32::from_gray(42));
        }
    }
    if let Some(id) = tex {
        ui.painter().image(*id, fit, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
}

/// The composition above, the preview below.
pub fn monitors(ui: &Ui, cx: &Cx, r: Rect) {
    let (s, comp) = (cx.s, &cx.s.comp);
    let shape = vec2(comp.width as f32, comp.height as f32);
    let what = match s.preview.as_ref().unwrap_or(&Selection::Comp) {
        Selection::Comp => "Composition".into(),
        Selection::Layer(l) => M::layer_name(comp, *l),
        Selection::Group(id) => comp.groups.iter().find(|g| g.id == *id).map(|g| g.name.clone()).unwrap_or_default(),
        Selection::Clip(l, c) => M::clip_at(comp, comp.deck, *l, *c).map(|c| c.name.clone()).unwrap_or_default(),
    };
    let h = ((r.height() - 4.0) / 2.0).floor();
    for (i, (name, key, foot)) in [("Composition Monitor", "comp", format!("{} × {}", comp.width, comp.height)), ("Preview Monitor", "preview", what)].into_iter().enumerate() {
        let m = rect(r.left(), r.top() + i as f32 * (h + 4.0), r.width(), h);
        head(ui, rect(m.left(), m.top(), m.width(), 24.0), name);
        picture(ui, Rect::from_min_max(pos2(m.left(), m.top() + 24.0), pos2(m.right(), m.bottom() - 20.0)), cx.tex.get(key), shape, key == "preview" && cx.s.settings.checker);
        let f = rect(m.left(), m.bottom() - 20.0, m.width(), 20.0);
        fill(ui, f, PANEL2);
        label(ui, f, &foot, font(12.0), mix(PANEL2, TEXT, 0.85), Align2::LEFT_CENTER);
    }
}

pub fn status(ui: &Ui, r: Rect, message: &str, bad: bool, fresh: bool) {
    fill(ui, r, PANEL);
    let (text, col) = match message {
        m if m.is_empty() || !fresh => ("Click a clip's picture to play it, its name to preview it.", DIM),
        m => (m, if bad { RED } else { TEXT }),
    };
    label(ui, r, text, font(12.0), col, Align2::LEFT_CENTER);
}
