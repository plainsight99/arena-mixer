//! Media Manager: the files of the show, finding the missing ones, and copying all of them into one folder.
use super::rows::{cut_left, cut_right};
use super::show::{pick, Pick};
use super::*;
use crate::files;
use egui::{vec2, Align2, Sense};
use std::path::Path;

/// A file a clip uses.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub clip: String,
    pub name: String,
    pub path: String,
    /// "video", "image", "audio", "sequence" (a folder), or "sound" for one that was added to a clip.
    pub kind: &'static str,
}

pub fn items(comp: &Comp) -> Vec<Item> {
    comp.persistent.iter().map(|p| &p.clip).chain(comp.decks.iter().flat_map(|d| d.clips.iter().flatten().flatten())).flat_map(files_of).collect()
}

/// The file of the picture (or of a sound clip).
pub fn of(c: &Clip) -> Option<Item> {
    files_of(c).into_iter().find(|i| i.kind != "sound")
}

fn files_of(c: &Clip) -> Vec<Item> {
    let mut out = vec![];
        let mut add = |kind, name: String, path: &str| out.push(Item { clip: c.id.clone(), name, path: path.into(), kind });
        for kind in ["video", "image", "audio", "sequence"] {
            if c.source.is(&[kind]) {
                add(kind, c.name.clone(), c.source.str(if kind == "sequence" { "dir" } else { "path" }));
            }
        }
        if let Some(p) = &c.audio.path {
            add("sound", format!("{} (sound)", c.name), p);
        }
    out
}

fn point(comp: &mut Comp, i: &Item, to: &str) {
    let Some(c) = Clip::find(comp, &i.clip) else { return };
    match i.kind {
        "sound" => c.audio.path = Some(to.into()),
        "sequence" => {
            c.source.set("dir", to);
            c.source.set("files", files::sequence(Path::new(to)));
        }
        _ => c.source.set("path", to),
    }
}

/// Which files are there?
pub fn look(s: &Session, st: &mut State) {
    let list = items(&s.comp);
    st.jobs.aside(move || {
        let there: HashMap<String, bool> = list.into_iter().map(|i| (i.path.clone(), Path::new(&i.path).exists())).collect();
        move |_: &mut Session, st: &mut State| st.there = there
    });
}

/// Let these files be read again: they may play now.
pub fn again(st: &mut State, paths: impl IntoIterator<Item = String>) {
    st.forget.extend(paths);
}

/// Point clips at other files: old path, new path.
fn move_to(s: &mut Session, st: &mut State, to: &HashMap<String, String>) {
    st.remember(s);
    for i in items(&s.comp) {
        if let Some(new) = to.get(&i.path).filter(|n| **n != i.path) {
            point(&mut s.comp, &i, new);
        }
    }
    again(st, to.values().cloned());
    look(s, st);
}

pub fn replace(st: &mut State, i: Item) {
    let what = if i.kind == "sequence" { Pick::Folder } else { Pick::Files(files::endings(if i.kind == "sound" { "audio" } else { i.kind })) };
    pick(st, what, move |s, st, paths| {
        let new = paths[0].to_string_lossy().to_string();
        st.remember(s);
        point(&mut s.comp, &i, &new);
        s.status = format!("Replaced the file of {}.", i.name);
        again(st, [new]);
        look(s, st);
    });
}

pub fn show_file(cx: &Cx, path: &str) {
    let path = path.to_string();
    cx.act(move |s| {
        if let Err(e) = files::reveal(Path::new(&path)) {
            s.status = e;
        }
    });
}

fn many(n: usize) -> String {
    format!("{n} file{}", if n == 1 { "" } else { "s" })
}

pub fn window(ui: &Ui, cx: &Cx) {
    menu::window(ui, cx, "Media Manager", vec2(860.0, 500.0), |ui, r| {
        let all = items(&cx.s.comp);
        let there = |i: &Item| cx.st.there.get(&i.path).copied().unwrap_or(true);
        let mut unique: Vec<String> = all.iter().map(|i| i.path.clone()).collect();
        unique.sort();
        unique.dedup();
        let missing: Vec<String> = unique.iter().filter(|p| cx.st.there.get(*p) == Some(&false)).cloned().collect();
        let mut top = rect(r.left(), r.top(), r.width(), 24.0);
        let have: Vec<String> = unique.iter().filter(|p| !missing.contains(p)).cloned().collect();
        let button = |ui: &Ui, r: Rect, name: &str, on: bool, tip: &str| {
            let look = Look::new(4.8);
            cx.button(ui, &format!("media:{name}"), r, Face::Text(name), if on { look } else { Look { fg: FAINT, ..look } }, tip) && on
        };
        if button(ui, cut_right(&mut top, 110.0), "Collect Media…", !have.is_empty(), "Copy every file of this show into one folder and let the clips use the copies") {
            cx.state(move |_, st| pick(st, Pick::Folder, move |s, st, dirs| {
                s.status = format!("Copying {}…", many(have.len()));
                st.jobs.aside(move || {
                    let r = files::collect(&have, &dirs[0]);
                    move |s: &mut Session, st: &mut State| match r {
                        Ok(to) => {
                            move_to(s, st, &to);
                            let failed = have.len() - to.len();
                            let bad = if failed > 0 { format!(" {} couldn't be copied and stay where they are.", many(failed)) } else { String::new() };
                            s.status = format!("Collected {} into {}.{bad} Save the show to keep the new places.", many(to.len()), dirs[0].display());
                        }
                        Err(e) => s.status = format!("Couldn't collect the media: {e}"),
                    }
                });
            }));
        }
        let gone = missing.clone();
        if button(ui, cut_right(&mut top, 90.0), "Reconnect…", !missing.is_empty(), "Choose the folder the missing files are in now. The folders inside it are searched too.") {
            cx.state(move |_, st| pick(st, Pick::Folder, move |s, st, dirs| {
                s.status = "Looking for the missing files…".into();
                st.jobs.aside(move || {
                    let found = files::find(&dirs[0], &gone);
                    move |s: &mut Session, st: &mut State| {
                        s.status = format!("Found {} of {} missing files.", found.len(), gone.len());
                        if !found.is_empty() {
                            move_to(s, st, &found);
                        }
                    }
                });
            }));
        }
        label(ui, top, &format!("{} in this show, {} missing", many(unique.len()), missing.len()), font(12.0), if missing.is_empty() { TEXT } else { RED }, Align2::LEFT_CENTER);
        let list = Rect::from_min_max(egui::pos2(r.left(), top.bottom() + 6.0), r.max);
        fill(ui, list, PANEL2);
        panels::scroll(ui, list, "media", |ui| {
            if all.is_empty() {
                panels::empty(ui, "This show uses no files.");
            }
            for (n, i) in all.iter().enumerate() {
                let (whole, res) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
                if !ui.is_rect_visible(whole) {
                    continue;
                }
                let mut r = whole.shrink2(vec2(0.0, 2.0));
                r.max.x -= 8.0;
                let ok = there(i);
                if button_at(ui, cx, cut_right(&mut r, 62.0), n, "Replace…") {
                    let i = i.clone();
                    cx.state(move |_, st| replace(st, i));
                }
                let show = cut_right(&mut r, 46.0);
                if ok && button_at(ui, cx, show, n, "Show") {
                    show_file(cx, &i.path);
                }
                label(ui, cut_left(&mut r, 220.0), &i.name, font(12.0), TEXT, Align2::LEFT_CENTER);
                label(ui, r, &if ok { i.path.clone() } else { format!("Missing: {}", i.path) }, font(11.5), if ok { DIM } else { RED }, Align2::LEFT_CENTER);
                res.on_hover_text(&i.path);
            }
        });
    });
}

fn button_at(ui: &Ui, cx: &Cx, r: Rect, n: usize, name: &str) -> bool {
    cx.button(ui, &format!("media:{n}:{name}"), r, Face::Text(name), Look::new(4.6), "")
}
