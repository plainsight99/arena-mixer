//! Recording and snapshots: the Record list, the button in the title bar, and what is done with the files.
use super::rows::Rows;
use super::*;
use crate::files;
use crate::record::{self as R, Movie, News, Order, What};
use crate::rules::constants as K;
use crate::rules::types::Source;
use serde_json::json;
use std::path::PathBuf;

pub const TIP: &str = "Record the picture and the sound to disk (⇧⌘R). Click again to stop; the movie then goes into an empty slot.";

/// Where movies and pictures are saved.
pub fn folder(st: &State) -> Option<PathBuf> {
    st.store.dir.as_ref().map(|d| d.join("Recorded"))
}

/// A file for something of this name, with the time in it.
fn file(st: &State, s: &mut Session, name: &str, ending: &str) -> Option<PathBuf> {
    let Some(dir) = folder(st) else {
        s.status = "Nothing is saved in a check run.".into();
        return None;
    };
    Some(dir.join(format!("{} {}.{ending}", files::safe(name), chrono::Local::now().format("%Y-%m-%d %H-%M-%S"))))
}

pub fn toggle(s: &mut Session, st: &mut State) {
    match st.recording {
        R::State::On(_) => st.orders.push(Order::Stop),
        R::State::Saving => s.status = "The last recording is still being saved.".into(),
        R::State::Off => {
            let name = s.comp.name.clone();
            let Some(path) = file(st, s, &name, "mp4") else { return };
            let set = &s.settings;
            let bits = K::RECORD_QUALITIES.iter().find(|q| q.0 == set.record_quality).unwrap_or(&K::RECORD_QUALITIES[1]).1 as u32;
            st.orders.push(Order::Start(Movie { path, preview: set.record_source == "Preview", bits, sound: set.record_audio }));
            s.status = "Recording…".into();
        }
    }
}

/// A picture of the output.
pub fn output(s: &mut Session, st: &mut State) {
    let name = format!("{} output", s.comp.name);
    if let Some(path) = file(st, s, &name, "png") {
        st.orders.push(Order::Shot(None, path));
    }
}

/// A picture of a clip as it looks now.
pub fn clip(s: &mut Session, st: &mut State, l: usize, c: usize) {
    let Some(name) = M::clip_at(&s.comp, s.comp.deck, l, c).map(|c| c.name.clone()) else { return };
    if let Some(path) = file(st, s, &name, "png") {
        st.orders.push(Order::Shot(Some((l, c)), path));
    }
}

/// A file is there, or couldn't be made.
pub fn news(s: &mut Session, st: &mut State, n: News) {
    let what = if n.what == What::Movie { "recording" } else { "snapshot" };
    let path = match n.file {
        Ok(p) => p,
        Err(e) => {
            st.bad = Some(format!("Couldn't save the {what}: {e}"));
            return;
        }
    };
    s.status = format!("Saved the {what} to {}", path.display());
    // a movie goes into the layer that is selected, the picture of a clip into the bottom one
    let to = match n.what {
        What::Movie if s.settings.after_recording != K::AFTER_RECORDING[0] => Some((panels::layer_in_view(s), "video")),
        What::Clip => Some((0, "image")),
        _ => None,
    };
    if let Some((l, kind)) = to {
        st.remember(s);
        let c = M::first_empty(&mut s.comp, &mut s.rt, l, 0);
        let clip = s.settings.new_clip(Clip::new(Source::new(json!({ "type": kind, "path": path.to_string_lossy() })), None));
        put(s, l, c, Some(clip));
    }
    st.recorded = Some(path);
}

pub fn show_file(s: &mut Session, st: &mut State) {
    if let Some(Err(e)) = st.recorded.as_ref().map(|p| files::reveal(p)) {
        s.status = e;
    }
}

/// How long it has been recording, as "1:05".
pub fn time(st: &State) -> Option<String> {
    let R::State::On(since) = st.recording else { return None };
    let t = since.elapsed().as_secs();
    Some(if t < 3600 { format!("{}:{:02}", t / 60, t % 60) } else { format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60) })
}

pub fn panel(ui: &mut Ui, cx: &Cx, r: Rect) {
    let (s, on) = (&cx.s.settings, time(cx.st));
    let text = match (&on, cx.st.recording) {
        (Some(t), _) => format!("■  STOP   {t}"),
        (_, R::State::Saving) => "Saving…".into(),
        _ => "●  RECORD".into(),
    };
    let big = rect(r.left() + 6.0, r.top() + 6.0, r.width() - 12.0, 42.0);
    if cx.button(ui, "record:big", big, Face::Text(&text), Look::new(6.0).on(on.is_some(), RED), TIP) {
        cx.state(toggle);
    }
    let body = Rect::from_min_max(egui::pos2(r.left(), big.bottom() + 6.0), r.max);
    cx.steps.set(Steps::None);
    panels::scroll(ui, body, "record", |ui| {
        let mut p = Rows::new(cx, ui, Of::Comp, "record");
        p.section("Recording", "Recording");
        p.pick("Source", &["Composition", "Preview"], &s.record_source, "", |s, v| s.settings.record_source = v);
        p.check("Sound", "record the sound of the mix with the picture", s.record_audio, |s, v| s.settings.record_audio = v);
        let k = s.size();
        p.info("Size", &format!("{} × {}, {} pictures a second", (cx.s.comp.width * k).round(), (cx.s.comp.height * k).round(), R::FPS), DIM);
        p.pick("After Recording", K::AFTER_RECORDING, &s.after_recording, "", |s, v| s.settings.after_recording = v);
        let names: Vec<String> = K::RECORD_QUALITIES.iter().map(|q| format!("H264 {}", q.0)).collect();
        let now = K::RECORD_QUALITIES.iter().position(|q| q.0 == s.record_quality).unwrap_or(1);
        p.pick_nth("Preset", &names.iter().map(|n| &**n).collect::<Vec<_>>(), now, "4, 10 or 24 million bits a second", |s, i| s.settings.record_quality = K::RECORD_QUALITIES[i].0.into());
        p.info("Folder", &folder(cx.st).map_or("Nothing is saved in a check run".into(), |d| d.display().to_string()), DIM);
        if cx.st.recorded.is_some() && p.buttons("Last", &[(Face::Text("Show the file"), "show", false)], "").is_some() {
            cx.state(show_file);
        }
    });
    cx.steps.set(Steps::Show);
}
