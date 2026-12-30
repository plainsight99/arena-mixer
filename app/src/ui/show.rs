//! Opening and saving, unsaved work, and what takes time: disks and file dialogs are used while the show goes on.
use super::*;
use crate::files::{self, Saved, Store};
use crate::rules::output::Screen;
use crate::rules::resolume;
use crate::rules::settings::Settings;
use crate::rules::types::Source;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

const AUTOSAVE_SECONDS: f64 = 30.0;

/// What is done with the show when a job is finished.
type Answer = Box<dyn FnOnce(&mut Session, &mut State) + Send>;
type Job = Box<dyn FnOnce() -> Answer + Send>;

/// Work away from the window. Saving goes through one line, so what is saved last is what stays.
pub struct Jobs {
    line: Sender<Job>,
    done: Sender<Answer>,
    answers: Receiver<Answer>,
    pub open: usize,
}

impl Default for Jobs {
    fn default() -> Self {
        let (line, jobs) = channel::<Job>();
        let (done, answers) = channel();
        let to = done.clone();
        std::thread::spawn(move || jobs.into_iter().all(|j| to.send(j()).is_ok()));
        Jobs { line, done, answers, open: 0 }
    }
}

impl Jobs {
    /// Reading and writing of our own files, one after the other.
    pub fn line<A: FnOnce(&mut Session, &mut State) + Send + 'static>(&mut self, job: impl FnOnce() -> A + Send + 'static) {
        self.open += 1;
        let _ = self.line.send(Box::new(move || Box::new(job())));
    }

    /// What can take long, beside the others.
    pub fn aside<A: FnOnce(&mut Session, &mut State) + Send + 'static>(&mut self, job: impl FnOnce() -> A + Send + 'static) {
        self.open += 1;
        let done = self.done.clone();
        std::thread::spawn(move || done.send(Box::new(job())));
    }
}

/// A question or a message with buttons.
pub struct Ask {
    pub title: String,
    pub lines: Vec<String>,
    pub buttons: Vec<(&'static str, Do)>,
}

pub fn tell(st: &mut State, title: &str, lines: Vec<String>) {
    st.ask = Some(Ask { title: title.into(), lines, buttons: vec![("OK", Box::new(|_, _| ()))] });
}

/// Files or a folder to be chosen by the person.
pub enum Pick {
    Files(Vec<&'static str>),
    Folder,
}

pub type Picked = Box<dyn FnOnce(&mut Session, &mut State, Vec<PathBuf>) + Send>;

pub fn pick(st: &mut State, what: Pick, then: impl FnOnce(&mut Session, &mut State, Vec<PathBuf>) + Send + 'static) {
    st.pick = Some((what, Box::new(then)));
}

/// Open the dialog that was asked for. The show must not be locked: the engine would wait for the dialog to appear.
pub fn open_dialog(st: &mut State) {
    let Some((what, then)) = st.pick.take() else { return };
    #[cfg(test)]
    {
        use rfd as _; // the tests choose without a dialog
        assert!(!matches!(what, Pick::Files(e) if e.is_empty()));
        let paths = std::mem::take(&mut st.choose);
        st.jobs.aside(move || move |s: &mut Session, st: &mut State| then(s, st, paths));
    }
    #[cfg(not(test))]
    {
        let dialog = rfd::AsyncFileDialog::new();
        // the dialog is made here, on the main thread; only waiting for it is done elsewhere
        let wait: std::pin::Pin<Box<dyn std::future::Future<Output = Vec<PathBuf>> + Send>> = match what {
            Pick::Files(endings) => {
                let f = dialog.add_filter("Files", &endings).pick_files();
                Box::pin(async { f.await.unwrap_or_default().iter().map(|f| f.path().to_path_buf()).collect() })
            }
            Pick::Folder => {
                let f = dialog.pick_folder();
                Box::pin(async { f.await.iter().map(|f| f.path().to_path_buf()).collect() })
            }
        };
        st.jobs.aside(move || {
            let paths = pollster::block_on(wait);
            move |s: &mut Session, st: &mut State| {
                if !paths.is_empty() {
                    then(s, st, paths);
                }
            }
        });
    }
}

// ---------- start and end ----------
/// The preferences, and the show to begin with: the one that is given, or else unsaved work, the last one, the example.
pub fn start(store: Store, given: Option<Comp>) -> (Session, State) {
    let mut told = String::new();
    let settings = store.settings().and_then(|v| v.and_then(Settings::open).map_err(|e| told = format!("The preferences couldn't be read: {e}")).ok()).unwrap_or_default();
    let mut settings = settings;
    settings.first_keys();
    let open = |v| M::open(v, &settings.layers);
    let last = settings.last_composition.as_ref().filter(|_| settings.reopen_last && given.is_none()).map(|n| store.load_show(n).and_then(open));
    if let Some(Err(e)) = &last {
        told = e.clone();
    }
    let unsaved = store.autosave().filter(|_| given.is_none()).and_then(|v| open(v).ok());
    let mut st = State { store, kept: settings.clone(), ..State::default() };
    let saved = given.or(last.and_then(Result::ok)).unwrap_or_else(|| Comp::example(&settings.layers));
    st.saved = Some(saved.clone());
    if unsaved.is_some() {
        told = "Brought back the unsaved changes from last time.".into();
    }
    let mut s = Session::new(unsaved.unwrap_or(saved));
    s.settings = settings;
    let screens = st.store.screens().map(|v| v.and_then(|v| crate::rules::output::open_screens(v, &s.comp)));
    match screens {
        Some(Ok(list)) if !list.is_empty() => s.screens = list,
        Some(Err(e)) => told = format!("The setup of Advanced Output couldn't be read: {e}"),
        _ => {}
    }
    if s.screens.is_empty() {
        s.screens.push(Screen::new(0, &s.comp, "Output"));
    }
    st.adv.kept.clone_from(&s.screens);
    s.status = told;
    M::trigger_first_clips(&s.comp, &mut s.rt);
    (s, st)
}

pub fn dirty(s: &Session, st: &State) -> bool {
    st.saved.as_ref() != Some(&s.comp)
}

fn json(comp: &Comp) -> serde_json::Value {
    serde_json::to_value(comp).unwrap_or_default()
}

/// Every frame: preferences and unsaved work are saved by themselves.
pub fn keep(s: &mut Session, st: &mut State, now: f64) {
    while let Ok(f) = st.jobs.answers.try_recv() {
        st.jobs.open -= 1;
        f(s, st);
    }
    if now - st.looked < 0.25 {
        return;
    }
    st.looked = now;
    st.dirty = dirty(s, st);
    // once the slider has come to rest
    if s.settings != st.kept && s.settings == st.changed {
        st.kept = s.settings.clone();
        let (store, v) = (st.store.clone(), s.settings.clone());
        st.jobs.line(move || {
            let r = serde_json::to_value(v).map_err(|e| e.to_string()).and_then(|v| store.save_settings(&v));
            move |s: &mut Session, _: &mut State| r.err().into_iter().for_each(|e| s.status = e)
        });
    }
    st.changed = s.settings.clone();
    if s.screens != st.adv.kept && s.screens == st.adv.changed {
        st.adv.kept = s.screens.clone();
        let (store, v) = (st.store.clone(), s.screens.clone());
        st.jobs.line(move || {
            let r = serde_json::to_value(v).map_err(|e| e.to_string()).and_then(|v| store.save_screens(&v));
            move |s: &mut Session, _: &mut State| r.err().into_iter().for_each(|e| s.status = e)
        });
    }
    st.adv.changed.clone_from(&s.screens);
    if now - st.autosave_at >= AUTOSAVE_SECONDS {
        st.autosave_at = now;
        if s.settings.autosave && st.dirty && st.autosaved.as_ref() != Some(&s.comp) {
            st.autosaved = Some(s.comp.clone());
            let (store, comp) = (st.store.clone(), s.comp.clone());
            st.jobs.line(move || {
                let r = store.save_autosave(Some(&json(&comp)));
                move |s: &mut Session, _: &mut State| r.err().into_iter().for_each(|e| s.status = e)
            });
        }
    }
}

/// The app ends, however it was told to: wait for what is being saved and keep what isn't.
pub fn finish(s: &Session, st: &mut State) {
    let (tx, rx) = channel();
    st.jobs.line(move || {
        let _ = tx.send(());
        |_: &mut Session, _: &mut State| ()
    });
    let _ = rx.recv_timeout(std::time::Duration::from_secs(10));
    if s.settings != st.kept {
        let _ = serde_json::to_value(&s.settings).map(|v| st.store.save_settings(&v));
    }
    if s.screens != st.adv.kept {
        let _ = serde_json::to_value(&s.screens).map(|v| st.store.save_screens(&v));
    }
    if s.settings.autosave && dirty(s, st) {
        let _ = st.store.save_autosave(Some(&json(&s.comp)));
    }
}

// ---------- open and save ----------
/// Do `then` when the show may go: asks when it has changes that aren't saved.
pub fn confirm(s: &mut Session, st: &mut State, then: Do) {
    if !dirty(s, st) {
        return then(s, st);
    }
    let drop: Do = Box::new(|s, st| {
        st.saved = Some(s.comp.clone());
        forget_autosave(st);
        // `after` was put there when the question was asked
        if let Some(then) = st.after.take() {
            then(s, st);
        }
    });
    st.after = Some(then);
    st.ask = Some(Ask {
        title: "Unsaved changes".into(),
        lines: vec![format!("\"{}\" has changes that aren't saved.", s.comp.name)],
        buttons: vec![("Cancel", Box::new(|_, st| st.after = None)), ("Don't Save", drop), ("Save", Box::new(save_checked))],
    });
}

fn forget_autosave(st: &mut State) {
    st.autosaved = None;
    let store = st.store.clone();
    st.jobs.line(move || {
        let _ = store.save_autosave(None);
        |_: &mut Session, _: &mut State| ()
    });
}

/// Save under the name of the show, then do what waits for it.
fn save_now(s: &mut Session, st: &mut State) {
    let (store, comp) = (st.store.clone(), s.comp.clone());
    st.jobs.line(move || {
        let r = store.save_show(&comp.name, &json(&comp));
        if r.is_ok() {
            let _ = store.save_autosave(None);
        }
        move |s: &mut Session, st: &mut State| {
            let then = st.after.take();
            match r {
                Ok(p) => {
                    s.status = format!("Saved to {}", p.display());
                    s.settings.last_composition = Some(comp.name.clone());
                    st.saved = Some(comp);
                    st.autosaved = None;
                    look_for_shows(st);
                    if let Some(then) = then {
                        then(s, st);
                    }
                }
                Err(e) => s.status = format!("Couldn't save: {e}"),
            }
        }
    });
}

/// Save. Asks before it takes the place of another show with this name.
pub fn save(s: &mut Session, st: &mut State) {
    st.after = None;
    save_checked(s, st);
}

fn save_checked(s: &mut Session, st: &mut State) {
    let name = s.comp.name.clone();
    if s.settings.last_composition.as_ref() == Some(&name) || !st.store.has(&name) {
        return save_now(s, st);
    }
    st.ask = Some(Ask {
        title: "Replace the saved show?".into(),
        lines: vec![format!("There already is a show called \"{name}\". Saving replaces it.")],
        buttons: vec![("Cancel", Box::new(|_, st| st.after = None)), ("Replace", Box::new(save_now))],
    });
}

pub fn save_as(cx: &Cx) {
    cx.ask("Save composition as", &cx.s.comp.name, |s, st, name| {
        s.comp.name = name;
        save(s, st);
    });
}

/// Play another show. `saved`: it is on the disk as it is.
fn use_show(s: &mut Session, st: &mut State, comp: Comp, saved: bool, name: Option<String>) {
    s.comp = comp;
    s.rt = crate::rules::model::Runtime::new(&s.comp);
    M::trigger_first_clips(&s.comp, &mut s.rt);
    st.saved = saved.then(|| s.comp.clone());
    (st.undo, st.redo, st.anim, st.autosaved) = (vec![], vec![], None, None);
    st.scroll = Vec2::ZERO;
    s.settings.last_composition = name;
    select(s, st, Selection::Comp);
}

pub fn open(s: &mut Session, st: &mut State, show: Saved) {
    st.window = None;
    confirm(s, st, Box::new(move |s, st| {
        let d = s.settings.layers.clone();
        st.jobs.line(move || {
            let r = Store::read_show(&show).and_then(|v| M::open(v, &d));
            move |s: &mut Session, st: &mut State| match r {
                Ok(comp) => {
                    s.status = format!("Opened {}", show.name);
                    let own = files::safe(&comp.name) == show.name;
                    // work that was never saved stays unsaved
                    let whole = !show.path.ends_with(".autosave.json");
                    let name = Some(comp.name.clone()).filter(|_| own && whole);
                    use_show(s, st, comp, whole, name);
                }
                Err(e) => {
                    s.status = e;
                    st.saved = None; // what is still open counts as not saved
                }
            }
        });
    }));
}

pub fn new(s: &mut Session, st: &mut State, example: bool) {
    confirm(s, st, Box::new(move |s, st| {
        let d = &s.settings.layers;
        let comp = if example { Comp::example(d) } else { Comp::empty(d) };
        use_show(s, st, comp, true, None);
    }));
}

pub fn delete(st: &mut State, name: String) {
    st.ask = Some(Ask {
        title: "Delete this show?".into(),
        lines: vec![format!("\"{name}\" is deleted from the disk. The media files it uses stay.")],
        buttons: vec![("Cancel", Box::new(|_, _| ())), ("Delete", Box::new(move |s, st| {
            if let Err(e) = st.store.delete_show(&name) {
                s.status = format!("Couldn't delete it: {e}");
            }
            look_for_shows(st);
        }))],
    });
}

/// The list of saved shows.
pub fn look_for_shows(st: &mut State) {
    let store = st.store.clone();
    st.jobs.line(move || {
        let all = store.shows();
        move |_: &mut Session, st: &mut State| st.shows = Some(all)
    });
}

/// A composition saved by Resolume Arena.
pub fn import(s: &mut Session, st: &mut State, path: PathBuf) {
    let d = s.settings.layers.clone();
    s.status = "Reading the Resolume composition…".into();
    st.jobs.aside(move || {
        let r = std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| resolume::import_composition(&t, &d));
        let missing = r.as_ref().map_or(0, |r| media::items(&r.comp).iter().filter(|i| !Path::new(&i.path).exists()).count());
        move |s: &mut Session, st: &mut State| match r {
            Err(e) => s.status = format!("Couldn't import: {e}"),
            Ok(r) => confirm(s, st, Box::new(move |s, st| {
                let c = &r.comp;
                let clips = c.decks.iter().flat_map(|d| d.clips.iter().flatten().flatten()).count() + c.persistent.len();
                let mut lines = vec![
                    format!("{}: {} × {}, {} layers, {} columns, {} decks, {clips} clips.", c.name, c.width, c.height, c.layers.len(), c.columns.len(), c.decks.len()),
                    if missing > 0 { format!("{missing} of {} media files are not where the show expects them. Composition › Media Manager › Reconnect… finds them in a folder you choose.", r.files) } else { format!("All {} media files were found.", r.files) },
                ];
                if !r.notes.is_empty() {
                    lines.push("Not carried over exactly:".into());
                    lines.extend(r.notes.iter().map(|n| format!("• {n}")));
                }
                lines.push("Composition › Save keeps it as an Arena Mixer composition.".into());
                use_show(s, st, r.comp, false, None);
                tell(st, "Imported from Resolume", lines);
            })),
        }
    });
}

// ---------- media ----------
/// Where a double click or a drop beside the grid goes: the selected slot, or the first empty one of the layer.
pub fn target(s: &mut Session) -> (usize, usize) {
    match s.sel {
        Selection::Clip(l, c) => (l, c),
        _ => {
            let l = panels::layer_in_view(s);
            (l, M::first_empty(&mut s.comp, &mut s.rt, l, 0))
        }
    }
}

/// Files into the slots from this one on. A folder of pictures becomes one clip.
pub fn load(s: &mut Session, st: &mut State, paths: Vec<PathBuf>, (l, first): (usize, usize)) {
    if let Some(p) = paths.iter().find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("avc"))) {
        return import(s, st, p.clone());
    }
    if let Some(p) = paths.iter().find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("xml"))) {
        return advanced::import(s, st, p.clone());
    }
    if let [dir] = &paths[..] {
        if dir.is_dir() {
            return sequence(s, st, dir.clone(), (l, first));
        }
    }
    let list: Vec<_> = paths.iter().filter_map(|p| Some((files::kind(p)?, p.to_string_lossy().to_string()))).collect();
    if list.is_empty() {
        s.status = "Only video, picture and sound files can be loaded.".into();
        return;
    }
    st.remember(s);
    for (i, (kind, path)) in list.iter().enumerate() {
        let c = first + i;
        while c >= s.comp.columns.len() {
            let end = s.comp.columns.len();
            M::add_column(&mut s.comp, &mut s.rt, end);
        }
        // a single sound dropped on a clip with a picture joins it
        let there = M::slot_at(&s.comp, s.comp.deck, l, c).and_then(|x| x.get_mut(&mut s.comp)).filter(|x| *kind == "audio" && list.len() == 1 && !x.source.is(&["audio"]));
        match there {
            Some(clip) => clip.audio.path = Some(path.clone()),
            None => {
                let clip = s.settings.new_clip(Clip::new(Source::new(json!({ "type": kind, "path": path })), None));
                put(s, l, c, Some(clip));
            }
        }
    }
    s.status = format!("Loaded {} file{}.", list.len(), if list.len() == 1 { "" } else { "s" });
}

pub fn sequence(_: &mut Session, st: &mut State, dir: PathBuf, (l, c): (usize, usize)) {
    st.jobs.aside(move || {
        let files = files::sequence(&dir);
        move |s: &mut Session, st: &mut State| {
            if files.len() < 2 {
                s.status = "That folder has no numbered pictures.".into();
            } else if l < s.comp.layers.len() && c < s.comp.columns.len() {
                st.remember(s);
                s.status = format!("Loaded {} pictures as one clip.", files.len());
                let clip = s.settings.new_clip(Clip::new(Source::new(json!({ "type": "sequence", "dir": dir.to_string_lossy(), "files": files, "fps": 25 })), None));
                put(s, l, c, Some(clip));
            }
        }
    });
}

/// Choose files for the slots from this one on.
pub fn choose_files(st: &mut State, at: Option<(usize, usize)>) {
    pick(st, Pick::Files(files::endings("")), move |s, st, paths| {
        let at = at.unwrap_or_else(|| target(s));
        load(s, st, paths, at);
    });
}
