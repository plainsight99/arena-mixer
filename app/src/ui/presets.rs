//! Presets: files in a folder of the Preferences that can be copied to another computer.
use super::*;
use serde_json::Value;

/// Read which presets there are.
pub fn look(st: &mut State, folder: String) {
    let store = st.store.clone();
    st.presets.clear();
    st.jobs.line(move || {
        let list = store.presets(&folder);
        move |_: &mut Session, st: &mut State| st.presets = list
    });
}

/// Save as… and Show presets folder. `now` gives what is saved.
pub fn save_items(ui: &mut Ui, cx: &Cx, folder: &str, example: &str, now: impl FnOnce(&Session) -> Value + 'static) {
    if cx.item(ui, "Save as…") {
        let folder = folder.to_string();
        cx.ask("Preset name", example, move |s, st, name| {
            let (store, v) = (st.store.clone(), now(s));
            st.jobs.line(move || {
                let r = store.save_preset(&folder, &name, &v);
                move |s: &mut Session, st: &mut State| {
                    s.status = r.map_or_else(|e| e, |p| format!("Saved the preset to {}", p.display()));
                    look(st, folder);
                }
            });
        });
    }
    if cx.item(ui, "Show presets folder") {
        let folder = folder.to_string();
        cx.state(move |s, st| {
            if let Err(e) = st.store.preset_folder(&folder).and_then(|d| crate::files::open_folder(&d)) {
                s.status = e;
            }
        });
    }
}

/// The presets on the disk, to load or to remove. `take` puts what was saved to use.
pub fn load_items(ui: &mut Ui, cx: &Cx, folder: &str, take: impl Fn(&mut Session, &mut State, Value) -> Result<(), String> + Copy + Send + 'static) {
    for name in &cx.st.presets {
        if cx.item(ui, name) {
            let (name, folder) = (name.clone(), folder.to_string());
            cx.state(move |_, st| {
                let store = st.store.clone();
                st.jobs.line(move || {
                    let r = store.load_preset(&folder, &name);
                    move |s: &mut Session, st: &mut State| {
                        s.status = r.and_then(|v| take(s, st, v)).map_or_else(|e| format!("{name} can't be used: {e}"), |()| format!("Loaded the preset \"{name}\"."));
                    }
                });
            });
        }
    }
    if !cx.st.presets.is_empty() {
        cx.submenu(ui, "Remove a preset", |ui| {
            for name in &cx.st.presets {
                if cx.item(ui, &format!("{name} ")) {
                    let (name, folder) = (name.clone(), folder.to_string());
                    cx.state(move |s, st| {
                        if let Err(e) = st.store.delete_preset(&folder, &name) {
                            s.status = e;
                        }
                        look(st, folder);
                    });
                }
            }
        });
    }
}
