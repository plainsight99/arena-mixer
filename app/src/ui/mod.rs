//! The main window. Drawing only reads the show; what a click or a drag asks for is collected and carried out after
//! the window is drawn (`Cx::act`, and `Cx::edit` for what can be undone).
mod advanced;
mod anim;
mod browser;
mod clip;
mod decks;
mod effects;
mod grid;
mod learn;
mod look;
mod media;
mod menu;
mod of;
mod panels;
mod panes;
mod prefs;
mod presets;
mod rows;
mod record;
mod report;
mod show;
mod start;

#[cfg(test)]
mod tests;

use crate::live::Shared;
use crate::rules::model as M;
use crate::rules::shortcuts::{Kind, Selection, Session};
use crate::rules::types::{Clip, Comp};
use egui::{Rect, TextureId, Ui, Vec2};
use look::*;
use of::{Of, Part};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};

pub use learn::Key;
pub use look::style;
pub use menu::{Display, Out};
pub use show::{finish, start};

/// Steps that can be undone.
const UNDO: usize = 80;

/// For what is done for its effect, not for what it returns.
fn done<T>(_: T) {}

type Do = Box<dyn FnOnce(&mut Session, &mut State)>;

/// A name being typed.
struct Rename {
    title: &'static str,
    text: String,
    fresh: bool,
    set: Box<dyn FnOnce(&mut Session, &mut State, String)>,
}

/// What the window remembers; the show itself is in the session.
#[derive(Default)]
pub struct State {
    /// The cameras and capture cards that were found; none before anyone looked.
    cameras: Option<Vec<String>>,
    /// The windows of other apps, once they have been asked for.
    windows: Option<Result<Vec<String>, String>>,
    undo: Vec<Comp>,
    redo: Vec<Comp>,
    clipboard: Option<Clip>,
    /// More than one clip selected: (layer, column).
    multi: BTreeSet<(usize, usize)>,
    /// How far the grid is scrolled.
    scroll: Vec2,
    rename: Option<Rename>,
    start: Option<start::Choice>,
    /// The properties in view, and the parts of them that are folded.
    tab: panels::Tab,
    folded: HashSet<String>,
    /// The list at the right.
    list: browser::List,
    /// The folder in the Files list, and what is in it once it has been read.
    folder: std::path::PathBuf,
    entries: Option<Result<Vec<crate::files::Entry>, String>>,
    shows: Option<Vec<crate::files::Saved>>,
    /// The parameter whose animation is open.
    anim: Option<anim::Open>,
    store: crate::files::Store,
    jobs: show::Jobs,
    /// The show as it is on the disk, and whether it has changed since.
    saved: Option<Comp>,
    dirty: bool,
    autosaved: Option<Comp>,
    autosave_at: f64,
    looked: f64,
    /// The preferences as they are on the disk, and as they were a moment ago.
    kept: crate::rules::settings::Settings,
    changed: crate::rules::settings::Settings,
    window: Option<menu::Win>,
    /// The tab of the Preferences.
    prefs: usize,
    ask: Option<show::Ask>,
    /// What waits for the show to be saved.
    after: Option<Do>,
    /// A file dialog to open.
    pick: Option<(show::Pick, show::Picked)>,
    /// What the person chooses in it, in tests.
    #[cfg(test)]
    choose: Vec<std::path::PathBuf>,
    /// Media Manager: which files are there.
    there: HashMap<String, bool>,
    /// Files to be opened anew.
    forget: Vec<String>,
    /// Output windows to open or close: "output" is the composition, "screen:<id>" a screen of Advanced Output.
    out: Vec<(String, Out)>,
    /// Those that are open.
    pub open: BTreeSet<String>,
    adv: advanced::Adv,
    quit: bool,
    /// The displays are to show their numbers.
    identify: bool,
    /// For the engine: recording and snapshots.
    orders: Vec<crate::record::Order>,
    recording: crate::record::State,
    /// The last file that came of it.
    recorded: Option<std::path::PathBuf>,
    /// Bad news from here, not from the engine.
    bad: Option<String>,
    /// The displays, for the Output menu.
    pub displays: Vec<Display>,
    /// Files held over the window by another app, and let go in it.
    pub hovering: bool,
    pub dropped: Vec<std::path::PathBuf>,
    /// The window is asked to close.
    pub close: bool,
    /// Where the clip in the Preview Monitor is, 0..1, when it doesn't play.
    preview_pos: f64,
    /// What happens when the mouse button is let go (Piano clips, tempo nudge, crossfader buttons).
    release: Vec<Do>,
    /// Where everything that can be clicked is, by name.
    targets: HashMap<String, Rect>,
    /// The message in the status bar, when it came, and whether it is bad news.
    told: (String, f64, bool),
    /// The last trouble the engine told.
    trouble: Option<String>,
    /// The graphics card, for the report.
    pub graphics: String,
    /// Keys that went down or up since the last frame, by their place on the keyboard.
    pub keys: Vec<Key>,
    /// A shortcut or learning took the key, so it does nothing else.
    taken: bool,
    /// The shortcut presets on the disk.
    presets: Vec<String>,
    /// The selection of the last frame.
    was: Option<Selection>,
    /// ⌘V was pressed (the window sees it before egui, which only knows text to paste).
    pub paste: bool,
}

impl State {
    /// What the app is asked to do. Taken after the frame: egui may draw one frame twice, and the second time nothing is clicked.
    pub fn asked(&mut self) -> Asked {
        Asked { outputs: std::mem::take(&mut self.out), quit: std::mem::take(&mut self.quit), identify: std::mem::take(&mut self.identify) }
    }

    /// Where something is, for check runs.
    pub fn place(&self, name: &str) -> Option<egui::Pos2> {
        self.targets.get(name).map(|r| r.center())
    }

    fn remember(&mut self, s: &Session) {
        self.undo.push(s.comp.clone());
        if self.undo.len() > UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn undo(&mut self, s: &mut Session, redo: bool) {
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        if let Some(comp) = from.pop() {
            to.push(std::mem::replace(&mut s.comp, comp));
            M::sync_layers(&s.comp, &mut s.rt);
            s.status = if redo { "Redo" } else { "Undo" }.into();
        }
    }
}

/// What is being dragged.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    /// Deck, layer, column.
    Clip(usize, usize, usize),
    Layer(usize),
}

/// What the window can't do by itself.
#[derive(Default)]
pub struct Asked {
    pub outputs: Vec<(String, Out)>,
    pub quit: bool,
    pub identify: bool,
}

/// What a change is a step of.
#[derive(Clone, Copy, Default, PartialEq)]
enum Steps {
    #[default]
    Show,
    /// The setup of Advanced Output, which has an undo of its own.
    Outputs,
    /// The preferences: nothing to undo.
    None,
}

/// What drawing needs.
struct Cx<'a> {
    s: &'a Session,
    st: &'a State,
    files: &'a HashMap<String, Option<crate::engine::media::VideoInfo>>,
    tex: &'a HashMap<String, TextureId>,
    todo: RefCell<Vec<Do>>,
    targets: RefCell<HashMap<String, Rect>>,
    steps: Cell<Steps>,
    /// The dropped files have found their place.
    taken: Cell<bool>,
    /// The controls a shortcut can be given to while learning: target, place, whether it is only the name of a clip.
    marks: RefCell<Vec<(String, Rect, bool)>>,
    seen: crate::control::Seen,
}

impl Cx<'_> {
    fn act(&self, f: impl FnOnce(&mut Session) + 'static) {
        self.state(move |s, _| f(s));
    }

    /// A change that can be undone.
    fn edit(&self, f: impl FnOnce(&mut Session) + 'static) {
        let steps = self.steps.get();
        self.state(move |s, st| {
            match steps {
                Steps::Show => st.remember(s),
                Steps::Outputs => st.adv.remember(&s.screens),
                Steps::None => {}
            }
            f(s);
        });
    }

    fn state(&self, f: impl FnOnce(&mut Session, &mut State) + 'static) {
        self.todo.borrow_mut().push(Box::new(f));
    }

    /// Do this when the mouse button is let go.
    fn on_release(&self, f: impl FnOnce(&mut Session) + 'static) {
        self.state(move |_, st| st.release.push(Box::new(move |s, _| f(s))));
    }

    /// Ask for a new name; an empty one changes nothing.
    fn rename(&self, title: &'static str, now: &str, set: impl FnOnce(&mut Session, String) + 'static) {
        self.ask(title, now, move |s, st, name| {
            st.remember(s);
            set(s, name);
        });
    }

    /// Ask for a name.
    fn ask(&self, title: &'static str, now: &str, set: impl FnOnce(&mut Session, &mut State, String) + 'static) {
        let text = now.to_string();
        self.state(move |_, st| st.rename = Some(Rename { title, text, fresh: true, set: Box::new(set) }));
    }

    /// What a value is at this moment: what its animation makes of it, or else `rest`.
    fn now(&self, id: &str, key: &str, rest: f64) -> f64 {
        self.s.rt.moving.get(&(id.to_string(), key.to_string())).copied().unwrap_or(rest)
    }

    /// The selected slots that hold a clip: several, or else the one selected clip.
    fn slots(&self) -> Vec<(usize, usize)> {
        slots(self.s, self.st)
    }
}

/// The number of a display, on that display.
pub fn identify(ui: &mut Ui, number: &str, name: &str) {
    let r = ui.ctx().content_rect();
    fill(ui, r, PANEL);
    ui.painter().rect_stroke(r, 0.0, egui::Stroke::new(3.0, accent()), egui::StrokeKind::Inside);
    label(ui, r.translate(egui::vec2(0.0, -16.0)), number, medium(150.0), accent(), egui::Align2::CENTER_CENTER);
    label(ui, Rect::from_min_max(egui::pos2(r.left(), r.bottom() - 60.0), r.max), name, font(16.0), TEXT, egui::Align2::CENTER_CENTER);
}

/// Select and preview, and show the properties that go with it.
fn select(s: &mut Session, st: &mut State, to: Selection) {
    st.multi.clear();
    st.tab = match to {
        Selection::Comp => panels::Tab::Comp,
        Selection::Group(_) => panels::Tab::Group,
        Selection::Layer(_) => panels::Tab::Layer,
        Selection::Clip(..) => st.tab,
    };
    s.select(to);
}

fn slots(s: &Session, st: &State) -> Vec<(usize, usize)> {
    let all = match s.sel {
        _ if !st.multi.is_empty() => st.multi.iter().copied().collect(),
        Selection::Clip(l, c) => vec![(l, c)],
        _ => vec![],
    };
    all.into_iter().filter(|(l, c)| M::clip_at(&s.comp, s.comp.deck, *l, *c).is_some()).collect()
}

fn put(s: &mut Session, l: usize, c: usize, clip: Option<Clip>) {
    let deck = s.comp.deck;
    M::set_slot(&mut s.comp, deck, l, c, clip);
}

/// Take the clip out of a slot, and off the output when it plays.
fn clear_slot(s: &mut Session, l: usize, c: usize) {
    if let Some(at) = M::playing_layer(&s.rt, s.comp.deck, l, c) {
        M::clear_layer(&s.comp, &mut s.rt, at);
    }
    put(s, l, c, None);
}

fn clear_selected(s: &mut Session, st: &mut State) {
    let list = slots(s, st);
    if !list.is_empty() {
        st.remember(s);
        list.into_iter().for_each(|(l, c)| clear_slot(s, l, c));
        st.multi.clear();
    }
}

fn copy(s: &mut Session, st: &mut State) {
    if let Selection::Clip(l, c) = s.sel {
        if let Some(clip) = M::clip_at(&s.comp, s.comp.deck, l, c) {
            s.status = format!("Copied {}", clip.name);
            st.clipboard = Some(clip.clone());
        }
    }
}

fn cut(s: &mut Session, st: &mut State) {
    copy(s, st);
    clear_selected(s, st);
}

fn paste(s: &mut Session, st: &mut State) {
    if let (Selection::Clip(l, c), Some(clip)) = (s.sel.clone(), &st.clipboard) {
        let clip = M::copy_clip(clip);
        st.remember(s);
        put(s, l, c, Some(clip));
    }
}

fn duplicate(s: &mut Session, st: &mut State) {
    let Selection::Clip(l, c) = s.sel else { return };
    if let Some(clip) = M::clip_at(&s.comp, s.comp.deck, l, c).map(M::copy_clip) {
        st.remember(s);
        let to = M::first_empty(&mut s.comp, &mut s.rt, l, c);
        put(s, l, to, Some(clip));
    }
}

/// Layers, groups and columns can go away while they are selected.
fn tidy(s: &mut Session, st: &mut State) {
    let (layers, columns) = (s.comp.layers.len(), s.comp.columns.len());
    let fit = |sel: &mut Selection| match sel {
        Selection::Layer(l) => *l = (*l).min(layers - 1),
        Selection::Clip(l, c) => (*l, *c) = ((*l).min(layers - 1), (*c).min(columns - 1)),
        Selection::Group(id) if s.comp.groups.iter().all(|g| g.id != *id) => *sel = Selection::Layer(0),
        _ => {}
    };
    fit(&mut s.sel);
    s.preview.as_mut().map(fit);
    st.multi.retain(|(l, c)| *l < layers && *c < columns);
}

fn keys(ui: &Ui, cx: &Cx) {
    if cx.st.ask.is_some() {
        return;
    }
    if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Q)) {
        return cx.state(menu::quit);
    }
    if cx.st.window.is_some() {
        return;
    }
    // a name or a number is being typed
    if cx.st.rename.is_some() || cx.st.start.is_some() || ui.ctx().text_edit_focused() {
        return;
    }
    if cx.st.paste {
        cx.state(paste);
    }
    // learning a shortcut uses every key itself
    if cx.s.learn.kind.is_some() {
        if ui.input(|i| i.modifiers.command && i.modifiers.shift && i.key_pressed(egui::Key::K)) {
            cx.act(|s| s.stop_learning());
        }
        return;
    }
    ui.input(|i| {
        for e in &i.events {
            match e {
                egui::Event::Copy => cx.state(copy),
                egui::Event::Cut => cx.state(cut),
                egui::Event::Key { key, pressed: true, modifiers: m, repeat, .. } => match key {
                    egui::Key::Z if m.command => {
                        let redo = m.shift;
                        cx.state(move |s, st| st.undo(s, redo));
                    }
                    egui::Key::N if m.command && !repeat => cx.state(|s, st| show::new(s, st, false)),
                    egui::Key::O if m.command && !repeat => cx.state(|s, st| menu::open_window(s, st, menu::Win::Open)),
                    egui::Key::S if m.command && m.shift && !repeat => show::save_as(cx),
                    egui::Key::S if m.command && !repeat => cx.state(show::save),
                    egui::Key::L if m.command && !repeat => cx.state(menu::new_layer),
                    egui::Key::Comma if m.command && !repeat => cx.state(|s, st| menu::open_window(s, st, menu::Win::Preferences)),
                    egui::Key::A if m.command && m.shift && !repeat => cx.state(|s, st| menu::open_window(s, st, menu::Win::Advanced)),
                    egui::Key::R if m.command && m.shift && !repeat => cx.state(record::toggle),
                    egui::Key::D if m.command && !repeat => cx.state(duplicate),
                    egui::Key::K if m.command && m.shift && !repeat => cx.state(|s, st| learn::start(s, st, Kind::Key)),
                    egui::Key::ArrowRight | egui::Key::ArrowLeft if m.command && m.shift => {
                        let way = if *key == egui::Key::ArrowRight { "deck:next" } else { "deck:prev" };
                        cx.act(move |s| s.perform(way, crate::rules::shortcuts::Event::press(true), 0.0));
                    }
                    egui::Key::Backspace | egui::Key::Delete if !repeat && !cx.st.taken => cx.state(clear_selected),
                    _ => {}
                },
                _ => {}
            }
        }
    });
}

fn rename_box(ui: &Ui, st: &mut State, s: &mut Session) {
    let Some(r) = &mut st.rename else { return };
    let mut done = None;
    let shown = egui::Modal::new(egui::Id::unique("rename")).frame(egui::Frame::popup(&ui.ctx().global_style()).inner_margin(14.0)).show(ui.ctx(), |ui| {
        ui.set_width(280.0);
        ui.label(r.title);
        ui.add_space(6.0);
        let field = ui.add(egui::TextEdit::singleline(&mut r.text).id(egui::Id::unique("rename text")).desired_width(f32::INFINITY));
        if std::mem::take(&mut r.fresh) {
            select_all(ui, field.id, &r.text);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            // the key is used up: a message that follows would take it as its answer
            if ui.button("OK").clicked() || ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
                done = Some(true);
            }
            if ui.button("Cancel").clicked() {
                done = Some(false);
            }
        });
    });
    if done.is_none() && shown.should_close() {
        done = Some(false);
    }
    if let Some(ok) = done {
        let r = st.rename.take().expect("it is open");
        let name = r.text.trim().to_string();
        if ok && !name.is_empty() {
            (r.set)(s, st, name);
        }
    }
}

pub fn draw(ui: &mut Ui, st: &mut State, shared: &Shared, tex: &HashMap<String, TextureId>, fps: f32) {
    let all = ui.ctx().content_rect();
    fill(ui, all, BG);
    let mut guard = shared.show.lock().unwrap();
    let show = &mut *guard;
    let error = shared.error.lock().unwrap().clone();
    let s = &mut show.session;
    st.preview_pos = show.preview_at.pos;
    let now = ui.input(|i| i.time);
    show::keep(s, st, now);
    st.recording = *shared.record.state.lock().unwrap();
    let news = std::mem::take(&mut *shared.record.news.lock().unwrap());
    news.into_iter().for_each(|n| record::news(s, st, n));
    set_accent(hex(&s.settings.primary).unwrap_or(MINT));
    if (ui.ctx().zoom_factor() - s.settings.ui_scale as f32).abs() > 1e-3 {
        ui.ctx().set_zoom_factor(s.settings.ui_scale as f32);
    }
    M::sync_layers(&s.comp, &mut s.rt);
    learn::input(ui, st, s, now);
    let cx = Cx { s, st, files: &show.files, tex, todo: Default::default(), targets: Default::default(), steps: Default::default(), taken: Default::default(), marks: Default::default(), seen: shared.seen.lock().unwrap().clone() };

    // from top to bottom: title bar, grid, decks, tempo, monitors and panels, status
    let row = |y: f32, h: f32| rect(all.left(), y, all.width(), h);
    let title = row(all.top(), 28.0);
    panes::title(ui, &cx, title, fps);
    let grid = row(title.bottom() + 1.0, grid::height(&cx, all.width()).min(all.height() * 0.56).floor());
    grid::draw(ui, &cx, grid);
    let decks = row(grid.bottom() + 5.0, 26.0);
    decks::deck_bar(ui, &cx, decks);
    let tempo = row(decks.bottom() + 1.0, 42.0);
    decks::tempo_bar(ui, &cx, tempo);
    let status = row(all.bottom() - 22.0, 22.0);
    // four columns: monitors, composition / group / layer, clip, lists
    let below = Rect::from_min_max(egui::pos2(all.left(), tempo.bottom() + 2.0), egui::pos2(all.right(), status.top() - 1.0));
    let w = ((below.width() - 12.0) / 4.0).floor();
    let column = |i: f32| rect(below.left() + i * (w + 4.0), below.top(), w, below.height());
    panes::monitors(ui, &cx, column(0.0));
    panels::draw(ui, &cx, column(1.0));
    clip::draw(ui, &cx, column(2.0));
    browser::draw(ui, &cx, Rect::from_min_max(column(3.0).min, below.max));
    learn::marks(ui, &cx);
    anim::window(ui, &cx, tempo.top() - 6.0);
    let (message, at, bad) = &cx.st.told;
    panes::status(ui, status, message, *bad, now - at < 8.0);
    if !cx.st.dropped.is_empty() && !cx.taken.get() {
        let paths = cx.st.dropped.clone();
        cx.state(move |s, st| {
            let at = show::target(s);
            show::load(s, st, paths, at);
        });
    }
    menu::windows(ui, &cx);
    grid::dragged(ui, &cx);
    keys(ui, &cx);

    let Cx { todo, targets, .. } = cx;
    st.paste = false;
    st.dropped.clear();
    st.targets = targets.into_inner();
    for f in todo.into_inner() {
        f(s, st);
    }
    if !ui.input(|i| i.pointer.primary_down()) {
        for f in std::mem::take(&mut st.release) {
            f(s, st);
        }
    }
    show.preview_at.pos = st.preview_pos;
    rename_box(ui, st, s);
    start::window(ui, st, s);
    M::sync_layers(&s.comp, &mut s.rt);
    tidy(s, st);
    advanced::tidy(s, st);
    show.view = (st.window == Some(menu::Win::Advanced)).then(|| st.adv.view(&s.screens));
    menu::question(ui, st, s);
    if std::mem::take(&mut st.close) && st.ask.is_none() {
        menu::quit(s, st);
    }
    // the newest message is the one that is shown
    if error != st.trouble {
        st.trouble = error.clone();
        st.told = (error.unwrap_or_default(), now, true);
    }
    if !s.status.is_empty() {
        st.told = (std::mem::take(&mut s.status), now, false);
    }
    if let Some(e) = st.bad.take() {
        st.told = (e, now, true);
    }
    shared.record.orders.lock().unwrap().append(&mut st.orders);
    for path in std::mem::take(&mut st.forget) {
        show.files.remove(&path);
    }
    drop(guard);
    show::open_dialog(st);
}
