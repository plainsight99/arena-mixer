//! Help › Save diagnostic report: what is going on right now, in a file that can be sent to someone.
use super::*;
use serde_json::{json, Value};

pub fn save(ui: &Ui, cx: &Cx) {
    let (report, name) = (report(ui, cx), chrono::Local::now().format("report %Y-%m-%d %H.%M.%S").to_string());
    cx.state(move |_, st| {
        let store = st.store.clone();
        st.jobs.line(move || {
            let saved = store.save_preset("Debug", &name, &report);
            // a test opens no Finder window
            if let Some(p) = saved.as_ref().ok().filter(|_| !cfg!(test)) {
                let _ = crate::files::reveal(p);
            }
            move |s: &mut Session, st: &mut State| match saved {
                Ok(p) => s.status = format!("Report saved: {}", p.display()),
                Err(e) => st.bad = Some(format!("Couldn't save the report: {e}")),
            }
        });
    });
}

fn report(ui: &Ui, cx: &Cx) -> Value {
    let (s, comp) = (cx.s, &cx.s.comp);
    let clip = |c: &Clip| {
        let media = cx.files.get(c.source.str("path")).map(|f| f.as_ref().map(|f| json!({ "kind": f.how, "width": f.width, "height": f.height, "seconds": f.duration, "fps": f.fps })));
        // none: not opened yet; null: can't be played
        json!({ "clip": c, "media": media.map_or(json!("not opened"), |m| m.unwrap_or(Value::Null)) })
    };
    let layers: Vec<Value> = comp.layers.iter().enumerate().map(|(i, l)| {
        let playing = s.rt.layers.get(i).and_then(|r| r.playing.as_ref()).and_then(|p| Some(json!({ "deck": p.deck, "column": p.col + 1, "position": p.pos, "clip": clip(M::play_clip(comp, p)?) })));
        json!({ "name": M::layer_name(comp, i), "layer": l, "playing": playing })
    }).collect();
    let mut composition = json!(comp);
    if let Value::Object(c) = &mut composition {
        ["decks", "layers", "persistent"].iter().for_each(|k| drop(c.remove(*k)));
    }
    let screen = ui.ctx().content_rect().size();
    let selected = match s.sel {
        Selection::Clip(l, c) => M::clip_at(comp, comp.deck, l, c).map(clip),
        _ => None,
    };
    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "system": format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        "when": chrono::Local::now().to_rfc3339(),
        "window": [screen.x, screen.y, ui.ctx().pixels_per_point()],
        "graphics": cx.st.graphics,
        "ffmpeg": crate::find_ffmpeg().is_some(),
        "trouble": cx.st.trouble,
        "outputs": cx.st.open,
        "settings": { "renderScale": s.settings.render_scale, "keyPreset": s.settings.key_preset, "audio": s.settings.audio, "output": s.settings.output },
        "composition": composition,
        "deck": comp.decks.get(comp.deck).map(|d| &d.name),
        "layers": layers,
        "selected": { "what": format!("{:?}", s.sel), "clip": selected },
        "screens": s.screens,
    })
}
