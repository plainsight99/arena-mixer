//! The lists at the right: files, saved shows, effects and sources.
use super::effects::{add, hue, NewEffect};
use super::*;
use crate::files;
use crate::rules::constants as K;
use crate::rules::text;
use crate::rules::types::Source;
use egui::{pos2, vec2, Align2, Sense};
use serde_json::json;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum List {
    Files,
    Compositions,
    #[default]
    Effects,
    Sources,
    Record,
}

/// Dragged from the list of files.
pub struct File(pub PathBuf);

enum Kind {
    Generator(f64),
    Text(&'static str),
    Effect,
    Router(&'static str, String),
    Camera,
    Window,
}

fn sources(comp: &Comp, cameras: &[String], windows: &[String]) -> Vec<(&'static str, String, Kind)> {
    let gens = K::GENERATORS.iter().enumerate().map(|(i, g)| ("Generators", g.to_string(), Kind::Generator((i as f64 * 0.137) % 1.0)));
    let other = [("Text Block", Kind::Text("block")), ("Text Animator", Kind::Text("animator")), ("Effect Clip", Kind::Effect)].into_iter().map(|(n, k)| ("Other", n.to_string(), k));
    let layers = comp.layers.iter().enumerate().map(|(i, l)| ("Routing", format!("Layer Router: {}", M::layer_name(comp, i)), Kind::Router("layer", l.id.clone())));
    let groups = comp.groups.iter().map(|g| ("Routing", format!("Group Router: {}", g.name), Kind::Router("group", g.id.clone())));
    let cameras = cameras.iter().map(|c| ("Capture Devices", c.clone(), Kind::Camera));
    let windows = windows.iter().map(|w| ("Windows of other apps", w.clone(), Kind::Window));
    gens.chain(other).chain(layers).chain(groups).chain(cameras).chain(windows).collect()
}

/// A new Text Block ("block") or Text Animator ("animator").
pub fn text_clip(kind: &str) -> Clip {
    let mut c = Clip::new(text::new_source(kind), None);
    if kind == "animator" {
        text::apply_preset(&mut c, text::PRESETS[0]);
    }
    c
}

fn clip(name: &str, kind: &Kind) -> Clip {
    match kind {
        Kind::Generator(hue) => Clip::new(Source::generator(name, *hue), None),
        Kind::Text(kind) => text_clip(kind),
        Kind::Camera => Clip::new(Source::new(json!({ "type": "camera", "label": name })), Some(name)),
        Kind::Window => Clip::new(Source::new(json!({ "type": "camera", "label": format!("{}{name}", crate::camera::WINDOW) })), Some(name)),
        Kind::Effect => Clip::new(Source::new(json!({ "type": "effect" })), None),
        Kind::Router(what, id) => Clip::new(Source::new(json!({ "type": "router", *what: id })), name.split_once(": ").map(|n| format!("Router {}", n.1)).as_deref()),
    }
}

/// Put a clip in a slot and select it.
fn load(s: &mut Session, l: usize, c: usize, clip: Clip) {
    put(s, l, c, Some(clip));
    s.sel = Selection::Clip(l, c);
}

/// A source dropped on a slot.
pub fn take(ui: &Ui, cx: &Cx, r: Rect, l: usize, c: usize) {
    if let Some(clip) = dropped::<Clip>(ui, r, |_| true) {
        let clip = Clip::clone(&clip);
        cx.edit(move |s| {
            let clip = s.settings.new_clip(clip);
            load(s, l, c, clip);
        });
    }
}

/// What the effects of a double click go to.
fn selected(s: &Session) -> Of {
    let comp = &s.comp;
    match &s.sel {
        Selection::Clip(l, c) => M::clip_at(comp, comp.deck, *l, *c).map_or(Of::Comp, |c| Of::Clip(c.id.clone())),
        Selection::Layer(l) => Of::Layer(comp.layers[*l].id.clone()),
        Selection::Group(id) => Of::Group(id.clone()),
        Selection::Comp => Of::Comp,
    }
}

pub fn draw(ui: &mut Ui, cx: &Cx, r: Rect) {
    fill(ui, r, PANEL);
    if let Some(kind) = cx.s.learn.kind {
        return learn::panel(ui, cx, r, kind);
    }
    let now = cx.st.list;
    let tabs = [(List::Files, "Files", 0.15), (List::Compositions, "Compositions", 0.29), (List::Effects, "Effects", 0.18), (List::Sources, "Sources", 0.19), (List::Record, "Record", 0.19)];
    let mut x = r.left();
    for (list, name, w) in tabs {
        let w = (r.width() * w).floor();
        if panels::tab(ui, cx, &format!("browser:{name}"), rect(x, r.top(), w - 1.0, 24.0), name, list == now) {
            cx.state(move |_, st| st.list = list);
        }
        x += w;
    }
    let body = Rect::from_min_max(pos2(r.left(), r.top() + 25.0), r.max);
    match now {
        List::Files => return folder(ui, cx, body),
        List::Compositions => return compositions(ui, cx, body),
        List::Record => return record::panel(ui, cx, body),
        _ => {}
    }
    panels::scroll(ui, body, if now == List::Sources { "sources" } else { "effects" }, |ui| {
        let row = |ui: &mut Ui, h: f32| ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover()).0;
        let item = |ui: &Ui, r: Rect, name: &str, tip: &str| {
            let res = cx.area(ui, &format!("browser:{name}"), r, Sense::click_and_drag());
            if res.hovered() {
                fill(ui, r, HOVER);
            }
            label(ui, Rect::from_min_max(pos2(r.left() + 24.0, r.top()), r.max), name, font(12.0), TEXT, Align2::LEFT_CENTER);
            res.on_hover_text(tip)
        };
        if now == List::Effects {
            for (name, _) in K::EFFECTS {
                let r = row(ui, 22.0);
                let res = item(ui, r, name, "Drag onto a clip, a layer, a group or the composition, or double-click to add it to what is selected");
                label(ui, rect(r.left(), r.top(), 26.0, r.height()), "ƒ", font(12.0), accent(), Align2::CENTER_CENTER);
                if res.drag_started() {
                    res.dnd_set_drag_payload(NewEffect(name));
                }
                if res.double_clicked() {
                    add(cx, &selected(cx.s), name);
                }
            }
            return;
        }
        let Some(cameras) = &cx.st.cameras else {
            return cx.state(|_, st| look_for_cameras(st));
        };
        let mut part = "";
        let windows = cx.st.windows.as_ref().and_then(|w| w.as_deref().ok()).unwrap_or_default();
        for (head, name, kind) in sources(&cx.s.comp, cameras, windows) {
            if head != part {
                part = head;
                let r = row(ui, 24.0);
                fill(ui, r, PANEL2);
                label(ui, r, head, medium(12.0), TEXT, Align2::LEFT_CENTER);
            }
            let r = row(ui, 22.0);
            let res = item(ui, r, &name, "Drag onto a slot, or double-click to load it");
            let mark = rect(r.left(), r.top(), 26.0, r.height());
            match kind {
                Kind::Generator(h) => fill(ui, Rect::from_center_size(mark.center(), vec2(14.0, 10.0)), hue(h as f32)),
                Kind::Text(_) => label(ui, mark, "T", medium(12.0), DIM, Align2::CENTER_CENTER),
                Kind::Effect => label(ui, mark, "ƒ", font(12.0), DIM, Align2::CENTER_CENTER),
                Kind::Router(..) => sign(ui, mark, Face::Forward, 3.4, DIM),
                Kind::Camera | Kind::Window => label(ui, mark, "◉", font(12.0), DIM, Align2::CENTER_CENTER),
            }
            if res.drag_started() {
                res.dnd_set_drag_payload(clip(&name, &kind));
            }
            if res.double_clicked() {
                let clip = clip(&name, &kind);
                cx.edit(move |s| {
                    let (l, c) = show::target(s);
                    let clip = s.settings.new_clip(clip);
                    load(s, l, c, clip);
                });
            }
        }
        if cameras.is_empty() {
            let r = row(ui, 24.0);
            fill(ui, r, PANEL2);
            label(ui, r, "Capture Devices", medium(12.0), TEXT, Align2::LEFT_CENTER);
            panels::empty(ui, "No camera or capture card found.");
        }
        let r = row(ui, 24.0);
        if cx.button(ui, "browser:cameras", rect(r.left() + 4.0, r.top() + 2.0, 150.0, 20.0), Face::Text("Look for cameras again"), Look::new(4.6), "After a camera or capture card was connected") {
            cx.state(|_, st| look_for_cameras(st));
        }
        if cx.button(ui, "browser:windows", rect(r.left() + 158.0, r.top() + 2.0, 130.0, 20.0), Face::Text("Look for windows"), Look::new(4.6), "Show a window of another app, such as a browser, as a live clip") {
            cx.state(|_, st| {
                st.jobs.aside(|| {
                    let list = crate::camera::windows();
                    move |_: &mut Session, st: &mut State| st.windows = Some(list)
                });
            });
        }
        let r = row(ui, 24.0);
        if cx.button(ui, "browser:link", rect(r.left() + 4.0, r.top() + 2.0, 284.0, 20.0), Face::Text("Add a YouTube or web link…"), Look::new(4.6), "Paste a link; it becomes a clip in the selected slot") {
            cx.ask("Paste a YouTube or web link", "", |s, st, text| match crate::camera::link(&text) {
                Some(link) => {
                    st.remember(s);
                    let (l, c) = show::target(s);
                    let name = if link.contains("youtube.com/watch") { "YouTube" } else { link.split('/').nth(2).unwrap_or("Page") };
                    let clip = Clip::new(Source::new(json!({ "type": "camera", "label": format!("{}{link}", crate::camera::LINK) })), Some(name));
                    let clip = s.settings.new_clip(clip);
                    load(s, l, c, clip);
                }
                None => show::tell(st, "Add a link", vec![format!("\"{text}\" isn't a link. Copy it from the browser's address bar.")]),
            });
        }
        match &cx.st.windows {
            Some(Err(e)) => panels::empty(ui, e),
            Some(Ok(w)) if w.is_empty() => panels::empty(ui, "No window of another app is open."),
            _ => {}
        }
    });
}

/// The names of the cameras and capture cards; none is switched on for it.
fn look_for_cameras(st: &mut State) {
    st.cameras.get_or_insert_default();
    st.jobs.aside(|| {
        let list = crate::find_ffmpeg().map(|f| crate::camera::names(&f)).unwrap_or_default();
        move |_: &mut Session, st: &mut State| st.cameras = Some(list)
    });
}

/// A line in a list.
fn line(ui: &mut Ui, cx: &Cx, name: &str, text: &str, mark: Face, col: egui::Color32) -> egui::Response {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
    let res = cx.area(ui, name, r, Sense::click_and_drag());
    if ui.is_rect_visible(r) {
        if res.hovered() {
            fill(ui, r, HOVER);
        }
        sign(ui, rect(r.left(), r.top(), 26.0, r.height()), mark, if matches!(mark, Face::Text(_)) { 5.0 } else { 3.4 }, col);
        label(ui, Rect::from_min_max(pos2(r.left() + 24.0, r.top()), r.max), text, font(12.0), TEXT, Align2::LEFT_CENTER);
    }
    res
}

// ---------- files ----------
/// Read a folder and show it.
fn go(st: &mut State, dir: PathBuf) {
    st.folder = dir.clone();
    st.entries = None;
    st.jobs.aside(move || {
        let list = files::list(&dir);
        move |_: &mut Session, st: &mut State| {
            if st.folder == dir {
                st.entries = Some(list);
            }
        }
    });
}

fn folder(ui: &mut Ui, cx: &Cx, r: Rect) {
    let st = cx.st;
    if st.folder == Path::new("") {
        return cx.state(|_, st| {
            let movies = files::home().join("Movies");
            go(st, if movies.is_dir() { movies } else { files::home() });
        });
    }
    let mut top = rect(r.left() + 2.0, r.top() + 2.0, r.width() - 4.0, 20.0);
    let look = Look::new(4.6);
    if cx.button(ui, "files:open", rows::cut_right(&mut top, 48.0), Face::Text("Open…"), look, "Choose files for the selected slot") {
        cx.state(|_, st| show::choose_files(st, None));
    }
    let names = ["Movies", "Pictures", "Desktop", "Downloads", "Home"];
    let widths = names.map(|n| rows::text_width(ui, n, 11.0));
    let spare = (top.width() - widths.iter().sum::<f32>()) / 5.0 - 2.0;
    for (name, w) in names.into_iter().zip(widths) {
        if cx.button(ui, &format!("files:{name}"), rows::cut_left(&mut top, w + spare), Face::Text(name), Look::new(4.2), "") {
            let dir = if name == "Home" { files::home() } else { files::home().join(name) };
            cx.state(move |_, st| go(st, dir));
        }
    }
    let mut at = rect(r.left() + 2.0, r.top() + 24.0, r.width() - 4.0, 20.0);
    if let (true, Some(up)) = (cx.button(ui, "files:up", rows::cut_left(&mut at, 24.0), Face::Up, Look::new(3.4), "The folder this one is in"), st.folder.parent()) {
        let up = up.to_path_buf();
        cx.state(move |_, st| go(st, up));
    }
    if cx.button(ui, "files:again", rows::cut_right(&mut at, 24.0), Face::Redo, look, "Read the folder again") {
        let dir = st.folder.clone();
        cx.state(move |_, st| go(st, dir));
    }
    label(ui, at, &st.folder.display().to_string(), font(11.5), DIM, Align2::LEFT_CENTER);
    let body = Rect::from_min_max(pos2(r.left(), at.bottom() + 3.0), r.max);
    panels::scroll(ui, body, &st.folder.display().to_string(), |ui| match &st.entries {
        None => panels::empty(ui, "Reading the folder…"),
        Some(Err(e)) => panels::empty(ui, e),
        Some(Ok(list)) if list.is_empty() => panels::empty(ui, "No videos, pictures or sound files here."),
        Some(Ok(list)) => {
            for e in list {
                let mark = match e.kind {
                    None => (Face::Forward, DIM),
                    Some("video") => (Face::Forward, accent()),
                    Some("image") => (Face::Stop, accent()),
                    _ => (Face::Wave, accent()),
                };
                let res = line(ui, cx, &format!("file:{}", e.name), &e.name, if e.kind.is_none() { Face::Lines } else { mark.0 }, mark.1);
                let path = e.path.clone();
                if e.kind.is_none() {
                    if res.clicked() {
                        let path = path.clone();
                        cx.state(move |_, st| go(st, path));
                    }
                    res.context_menu(|ui| {
                        if cx.item(ui, "Load as image sequence") {
                            cx.state(move |s, st| {
                                let at = show::target(s);
                                show::sequence(s, st, path, at);
                            });
                        }
                    });
                } else {
                    if res.drag_started() {
                        res.dnd_set_drag_payload(File(path.clone()));
                    }
                    if res.double_clicked() {
                        cx.state(move |s, st| {
                            let at = show::target(s);
                            show::load(s, st, vec![path], at);
                        });
                    }
                    res.on_hover_text("Drag onto a slot, or double-click to load it into the selected one");
                }
            }
        }
    });
}

// ---------- compositions ----------
fn compositions(ui: &mut Ui, cx: &Cx, r: Rect) {
    let mut top = rect(r.left() + 2.0, r.top() + 2.0, r.width() - 4.0, 20.0);
    let w = (top.width() - 4.0) / 3.0;
    if cx.button(ui, "shows:save", rows::cut_left(&mut top, w), Face::Text("Save"), Look::new(4.8), "") {
        cx.state(show::save);
    }
    if cx.button(ui, "shows:as", rows::cut_left(&mut top, w), Face::Text("Save As…"), Look::new(4.8), "") {
        show::save_as(cx);
    }
    if cx.button(ui, "shows:new", rows::cut_left(&mut top, w), Face::Text("New"), Look::new(4.8), "") {
        cx.state(|s, st| show::new(s, st, false));
    }
    panels::scroll(ui, Rect::from_min_max(pos2(r.left(), r.top() + 26.0), r.max), "compositions", |ui| shows(ui, cx, "show"));
}

/// The saved shows; a double click opens one.
pub fn shows(ui: &mut Ui, cx: &Cx, scope: &str) {
    let Some(list) = &cx.st.shows else {
        return cx.state(|_, st| {
            st.shows = Some(vec![]);
            show::look_for_shows(st);
        });
    };
    if list.is_empty() {
        panels::empty(ui, "Saved compositions appear here.");
    }
    for s in list {
        let res = line(ui, cx, &format!("{scope}:{}", s.name), &s.name, Face::Text("◆"), accent());
        let open = |cx: &Cx| {
            let s = s.clone();
            cx.state(move |session, st| show::open(session, st, s));
        };
        if res.double_clicked() {
            open(cx);
        }
        res.context_menu(|ui| {
            if cx.item(ui, "Open") {
                open(cx);
            }
            if cx.item_as(ui, "Delete…", "", false, true) {
                let name = s.name.clone();
                cx.state(move |_, st| show::delete(st, name));
            }
        });
    }
}
