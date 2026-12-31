//! The menus at the top, and the windows and questions that open over everything.
use super::rows::text_width;
use super::show;
use super::*;
use egui::{pos2, vec2, Align2, Sense};

/// A window over the show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Win {
    Preferences,
    Media,
    Open,
    Keys,
    Advanced,
}

/// Where the finished picture goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Out {
    Closed,
    Window,
    /// Full screen on the display with this number.
    Display(usize),
}

/// A display connected to this computer.
#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    pub name: String,
    pub size: (u32, u32),
}

const KEYS: [(&str, &str); 18] = [
    ("⌘N", "New composition"),
    ("⌘O", "Open a composition"),
    ("⌘S / ⇧⌘S", "Save / save as"),
    ("⌘,", "Preferences"),
    ("⌘Z / ⇧⌘Z", "Undo / redo"),
    ("⌘X / ⌘C / ⌘V", "Cut / copy / paste clip"),
    ("⌘D", "Duplicate clip to the next empty slot"),
    ("⌫", "Clear the selected slots"),
    ("⌘L", "New layer"),
    ("⇧⌘A", "Advanced Output"),
    ("⇧⌘R", "Start / stop recording"),
    ("⇧⌘K", "Edit the keyboard shortcuts"),
    ("⇧⌘← / ⇧⌘→", "Previous / next deck"),
    ("⇧ or ⌘ click", "Select several clips"),
    ("⌥ while dropping", "Copy a clip instead of moving it"),
    ("F", "Full screen, in the output window"),
    ("Esc", "Close a window"),
    ("⌘Q", "Quit"),
];

pub fn new_layer(s: &mut Session, st: &mut State) {
    st.remember(s);
    let end = s.comp.layers.len();
    let d = s.settings.layers.clone();
    M::add_layer(&mut s.comp, &mut s.rt, &d, end);
}

pub fn open_window(s: &Session, st: &mut State, w: Win) {
    match w {
        Win::Media => media::look(s, st),
        Win::Open => show::look_for_shows(st),
        Win::Advanced => advanced::open(st),
        _ => {}
    }
    st.window = Some(w);
}

/// The menus from the left of `r`; where they end is returned.
pub fn bar(ui: &mut Ui, cx: &Cx, r: Rect) -> f32 {
    let mut x = r.left() + 4.0;
    let list: [(&str, &dyn Fn(&mut Ui)); 10] = [
        ("Arena", &|ui| arena(ui, cx)),
        ("Composition", &|ui| composition(ui, cx)),
        ("Deck", &|ui| deck(ui, cx)),
        ("Layer", &|ui| layer(ui, cx)),
        ("Column", &|ui| column(ui, cx)),
        ("Clip", &|ui| clip(ui, cx)),
        ("Output", &|ui| out(ui, cx)),
        ("Shortcuts", &|ui| learn::menu(ui, cx)),
        ("View", &|ui| view(ui, cx)),
        ("Help", &|ui| help(ui, cx)),
    ];
    for (name, f) in list {
        let w = text_width(ui, name, 12.0) + 14.0;
        let res = cx.button_response(ui, &format!("bar:{name}"), rect(x, r.top() + 3.0, w, r.height() - 6.0), Face::Text(name), Look::new(5.0).bg(BAR), "");
        egui::Popup::menu(&res).show(|ui| {
            let room = ui.ctx().content_rect().height() - 60.0;
            egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room).show(ui, |ui| f(ui));
        });
        x += w;
    }
    x
}

fn arena(ui: &mut Ui, cx: &Cx) {
    if cx.item_as(ui, "Preferences…", "⌘,", false, true) {
        cx.state(|s, st| open_window(s, st, Win::Preferences));
    }
    if cx.item(ui, "About Arena Mixer") {
        cx.state(|_, st| {
            show::tell(st, "Arena Mixer", vec![format!("Version {}, built in Rust.", env!("CARGO_PKG_VERSION")), "A VJ mixer built to work like Resolume Arena.".into()]);
        });
    }
    cx.menu_line(ui);
    if cx.item_as(ui, "Quit", "⌘Q", false, true) {
        cx.state(quit);
    }
}

pub fn quit(s: &mut Session, st: &mut State) {
    show::confirm(s, st, Box::new(|_, st| st.quit = true));
}

fn composition(ui: &mut Ui, cx: &Cx) {
    let comp = &cx.s.comp;
    if cx.item_as(ui, "New", "⌘N", false, true) {
        cx.state(|s, st| show::new(s, st, false));
    }
    if cx.item_as(ui, "Open…", "⌘O", false, true) {
        cx.state(|s, st| open_window(s, st, Win::Open));
    }
    if cx.item_as(ui, "Save", "⌘S", false, true) {
        cx.state(show::save);
    }
    if cx.item_as(ui, "Save As…", "⇧⌘S", false, true) {
        show::save_as(cx);
    }
    cx.menu_line(ui);
    if cx.item(ui, "Open the example") {
        cx.state(|s, st| show::new(s, st, true));
    }
    if cx.item(ui, "Import Resolume composition…") {
        cx.state(|_, st| show::pick(st, show::Pick::Files(vec!["avc"]), |s, st, p| show::import(s, st, p[0].clone())));
    }
    if cx.item(ui, "Media Manager…") {
        cx.state(|s, st| open_window(s, st, Win::Media));
    }
    cx.menu_line(ui);
    if cx.item_as(ui, "Undo", "⌘Z", false, !cx.st.undo.is_empty()) {
        cx.state(|s, st| st.undo(s, false));
    }
    if cx.item_as(ui, "Redo", "⇧⌘Z", false, !cx.st.redo.is_empty()) {
        cx.state(|s, st| st.undo(s, true));
    }
    cx.menu_line(ui);
    if cx.item(ui, "Clear all layers") {
        cx.act(|s| (0..s.comp.layers.len()).for_each(|l| M::clear_layer(&s.comp, &mut s.rt, l)));
    }
    if cx.item_as(ui, "Bypass output", "", comp.bypass, true) {
        cx.edit(|s| s.comp.bypass = !s.comp.bypass);
    }
}

fn deck(ui: &mut Ui, cx: &Cx) {
    let comp = &cx.s.comp;
    let now = comp.deck;
    for (i, d) in comp.decks.iter().enumerate() {
        if cx.item_as(ui, &d.name, "", i == now, true) {
            cx.state(move |s, st| {
                s.comp.deck = i;
                st.multi.clear();
            });
        }
    }
    cx.menu_line(ui);
    if cx.item(ui, "New deck") {
        cx.edit(|s| M::add_deck(&mut s.comp));
    }
    if cx.item(ui, "Rename deck…") {
        cx.rename("Deck name", &comp.decks[now].name, move |s, v| s.comp.decks[now].name = v);
    }
}

fn layer(ui: &mut Ui, cx: &Cx) {
    if cx.item_as(ui, "New layer", "⌘L", false, true) {
        cx.state(new_layer);
    }
    cx.menu_line(ui);
    let l = panels::layer_in_view(cx.s);
    grid::layer_menu(ui, cx, l, |cx| cx.rename("Layer name", &cx.s.comp.layers[l].name, move |s, v| s.comp.layers[l].name = v));
}

fn column(ui: &mut Ui, cx: &Cx) {
    for (name, dir) in [("Trigger next column", 1), ("Trigger previous column", -1)] {
        if cx.item(ui, name) {
            cx.act(move |s| M::step_column(&s.comp, &mut s.rt, dir));
        }
    }
    cx.menu_line(ui);
    if cx.item(ui, "New column") {
        cx.edit(|s| {
            let end = s.comp.columns.len();
            M::add_column(&mut s.comp, &mut s.rt, end);
        });
    }
    let c = if let Selection::Clip(_, c) = cx.s.sel { Some(c) } else { None };
    if cx.item_as(ui, "Remove the selected column", "", false, c.is_some() && cx.s.comp.columns.len() > 1) {
        cx.edit(move |s| M::remove_column(&mut s.comp, &mut s.rt, c.expect("it is on")));
    }
}

fn clip(ui: &mut Ui, cx: &Cx) {
    if cx.item(ui, "Open files into slot…") {
        cx.state(|_, st| show::choose_files(st, None));
    }
    cx.menu_line(ui);
    let comp = &cx.s.comp;
    match cx.s.sel {
        Selection::Clip(l, c) => match M::clip_at(comp, comp.deck, l, c) {
            Some(clip) => grid::clip_menu(ui, cx, l, c, clip),
            None => {
                if cx.item_as(ui, "Paste", "⌘V", false, cx.st.clipboard.is_some()) {
                    cx.state(paste);
                }
            }
        },
        _ => cx.menu_head(ui, "No clip is selected"),
    }
    cx.menu_line(ui);
    for (name, dir) in [("Play all forward", 1), ("Play all backward", -1), ("Pause all", 0)] {
        if cx.item(ui, name) {
            cx.act(move |s| s.set_directions(dir));
        }
    }
}

fn out(ui: &mut Ui, cx: &Cx) {
    let open = cx.st.open.contains("output");
    let ask = |to: Out| cx.state(move |_, st| st.out.push(("output".into(), to)));
    cx.menu_head(ui, "Composition");
    if cx.item_as(ui, "Disabled", "", !open, true) {
        ask(Out::Closed);
    }
    if cx.item(ui, "Windowed") {
        ask(Out::Window);
    }
    for (i, d) in cx.st.displays.iter().enumerate() {
        if cx.item(ui, &format!("Full screen on {} ({} × {})", d.name, d.size.0, d.size.1)) {
            ask(Out::Display(i));
        }
    }
    if cx.item_as(ui, "Close all output windows", "", false, !cx.st.open.is_empty()) {
        cx.state(|_, st| st.out.extend(st.open.iter().map(|name| (name.clone(), Out::Closed))));
    }
    cx.menu_line(ui);
    cx.menu_head(ui, "Advanced Output");
    for (i, s) in cx.s.screens.iter().enumerate().filter(|(_, s)| s.kind == "Output") {
        cx.submenu(ui, &s.name, |ui| advanced::displays(ui, cx, i));
    }
    if cx.item_as(ui, "Advanced…", "⇧⌘A", false, true) {
        cx.state(|s, st| open_window(s, st, Win::Advanced));
    }
    if cx.item(ui, "Import Resolume Advanced Output (.xml)…") {
        cx.state(|_, st| advanced::choose_import(st));
    }
    let marks = &cx.s.settings.output;
    if cx.item_as(ui, "Show FPS", "", marks.fps, true) {
        cx.act(|s| s.settings.output.fps = !s.settings.output.fps);
    }
    if cx.item_as(ui, "Show Test Card", "", marks.test_card, true) {
        cx.act(|s| s.settings.output.test_card = !s.settings.output.test_card);
    }
    if cx.item_as(ui, "Show Display Info", "", marks.info, true) {
        cx.act(|s| s.settings.output.info = !s.settings.output.info);
    }
    cx.menu_line(ui);
    if cx.item(ui, "Identify Displays") {
        cx.state(|_, st| st.identify = true);
    }
    if cx.item(ui, "Open System Display Preferences") {
        cx.act(|s| {
            if let Err(e) = crate::files::display_settings() {
                s.status = e;
            }
        });
    }
    cx.menu_line(ui);
    if cx.item(ui, "Snapshot") {
        cx.state(record::output);
    }
    if cx.item_as(ui, if record::time(cx.st).is_some() { "Stop recording" } else { "Start recording" }, "⇧⌘R", false, true) {
        cx.state(record::toggle);
    }
    cx.submenu(ui, "Record quality", |ui| {
        for (name, _) in crate::rules::constants::RECORD_QUALITIES {
            if cx.item_as(ui, name, "", cx.s.settings.record_quality == *name, true) {
                cx.act(|s| s.settings.record_quality = name.to_string());
            }
        }
    });
    if cx.item_as(ui, "Show the last recording", "", false, cx.st.recorded.is_some()) {
        cx.state(record::show_file);
    }
}

fn view(ui: &mut Ui, cx: &Cx) {
    let s = &cx.s.settings;
    if cx.item_as(ui, "Show crossfader", "", s.show_crossfader, true) {
        cx.act(|s| s.settings.show_crossfader = !s.settings.show_crossfader);
    }
    if cx.item_as(ui, "Show layer transition controls", "", s.show_transition, true) {
        cx.act(|s| s.settings.show_transition = !s.settings.show_transition);
    }
    if cx.item_as(ui, "Show layer transport controls", "", s.show_layer_transport, true) {
        cx.act(|s| s.settings.show_layer_transport = !s.settings.show_layer_transport);
    }
    for (name, by) in [("Bigger clips", 0.1), ("Smaller clips", -0.1)] {
        if cx.item(ui, name) {
            cx.act(move |s| s.settings.clip_scale = (s.settings.clip_scale + by).clamp(0.6, 2.0));
        }
    }
}

fn help(ui: &mut Ui, cx: &Cx) {
    if cx.item(ui, "Keys") {
        cx.state(|s, st| open_window(s, st, Win::Keys));
    }
    if cx.item(ui, "Save diagnostic report") {
        report::save(ui, cx);
    }
}

/// A window over everything, with a head and a cross. `f` gets the room below the head.
pub fn window(ui: &Ui, cx: &Cx, title: &str, size: Vec2, f: impl FnOnce(&mut Ui, Rect)) {
    let size = size.min(ui.ctx().content_rect().size() - vec2(40.0, 40.0));
    let frame = egui::Frame::popup(&ui.ctx().global_style()).inner_margin(0.0);
    let close = || cx.state(|_, st| st.window = None);
    let shown = egui::Modal::new(egui::Id::unique(title)).frame(frame).show(ui.ctx(), |ui| {
        let (r, _) = ui.allocate_exact_size(size, Sense::hover());
        let head = rect(r.left(), r.top(), r.width(), 28.0);
        fill(ui, r, PANEL);
        fill(ui, head, BAR);
        label(ui, head, title, medium(13.0), TEXT, Align2::CENTER_CENTER);
        if cx.button(ui, "window:close", rect(head.right() - 28.0, head.top(), 28.0, 28.0), Face::Cross, Look::new(3.6).bg(BAR), "") {
            close();
        }
        f(ui, Rect::from_min_max(pos2(r.left(), head.bottom()), r.max).shrink(10.0));
    });
    if shown.should_close() {
        close();
    }
}

pub fn windows(ui: &Ui, cx: &Cx) {
    match cx.st.window {
        Some(Win::Preferences) => prefs::window(ui, cx),
        Some(Win::Advanced) => advanced::window(ui, cx),
        Some(Win::Media) => media::window(ui, cx),
        Some(Win::Open) => window(ui, cx, "Open composition", vec2(420.0, 420.0), |ui, r| {
            panels::scroll(ui, r, "open", |ui| browser::shows(ui, cx, "open"));
        }),
        Some(Win::Keys) => window(ui, cx, "Keys", vec2(440.0, 28.0 + 20.0 + (KEYS.len() + 1) as f32 * 22.0), |ui, r| {
            for (i, (key, what)) in KEYS.into_iter().enumerate() {
                let y = r.top() + i as f32 * 22.0;
                label(ui, rect(r.left(), y, 140.0, 22.0), key, medium(12.0), accent(), Align2::RIGHT_CENTER);
                label(ui, rect(r.left() + 150.0, y, r.width() - 150.0, 22.0), what, font(12.0), TEXT, Align2::LEFT_CENTER);
            }
            label(ui, rect(r.left(), r.top() + KEYS.len() as f32 * 22.0, r.width(), 22.0), "All other keys are yours: Shortcuts › Edit keyboard shortcuts.", font(12.0), DIM, Align2::CENTER_CENTER);
        }),
        None => {}
    }
}

/// The question that is open. The last button is the one Enter presses.
pub fn question(ui: &Ui, st: &mut State, s: &mut Session) {
    let Some(a) = &st.ask else { return };
    let mut hit = None;
    let mut places = vec![];
    let shown = egui::Modal::new(egui::Id::unique("question")).frame(egui::Frame::popup(&ui.ctx().global_style()).inner_margin(16.0)).show(ui.ctx(), |ui| {
        ui.set_width(if a.lines.iter().any(|l| l.len() > 90) { 560.0 } else { 360.0 });
        ui.label(egui::RichText::new(&a.title).font(medium(14.0)));
        ui.add_space(6.0);
        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            for l in &a.lines {
                ui.add(egui::Label::new(l).wrap());
                ui.add_space(4.0);
            }
        });
        ui.add_space(8.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            for (i, (name, _)) in a.buttons.iter().enumerate().rev() {
                let last = i + 1 == a.buttons.len();
                let text = egui::RichText::new(*name).color(if last { BLACK } else { TEXT });
                let res = ui.add(egui::Button::new(text).fill(if last { accent() } else { CELL }).min_size(vec2(74.0, 24.0)));
                places.push((format!("ask:{name}"), res.rect));
                if res.clicked() || (last && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                    hit = Some(i);
                }
            }
        });
    });
    st.targets.extend(places);
    if hit.is_none() && shown.should_close() {
        // the same as Cancel, or OK when that is all there is
        hit = Some(0);
    }
    if let Some(i) = hit {
        let a = st.ask.take().expect("it is open");
        if let Some((_, f)) = a.buttons.into_iter().nth(i) {
            f(s, st);
        }
    }
}
