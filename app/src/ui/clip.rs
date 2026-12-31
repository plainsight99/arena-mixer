//! The properties of the selected clip.
use super::rows::*;
use super::*;
use crate::rules::constants as K;
use crate::rules::text;
use egui::{pos2, vec2, Align2, CursorIcon, Sense};

pub fn draw(ui: &mut Ui, cx: &Cx, r: Rect) {
    fill(ui, r, PANEL);
    panes::head(ui, rect(r.left(), r.top(), r.width(), 24.0), "Clip");
    let body = Rect::from_min_max(pos2(r.left(), r.top() + 25.0), r.max);
    let comp = &cx.s.comp;
    let Selection::Clip(l, c) = cx.s.sel else {
        return panels::scroll(ui, body, "no clip", |ui| panels::empty(ui, "Select a clip to see its properties."));
    };
    let Some(clip) = M::clip_at(comp, comp.deck, l, c) else {
        let text = format!("Empty slot: {}, {}\n\nDrag a file or a source onto it, or right-click it.", M::layer_name(comp, l), comp.columns[c].name);
        return panels::scroll(ui, body, "no clip", |ui| panels::empty(ui, &text));
    };
    let of = Of::Clip(clip.id.clone());
    let name = rect(body.left(), body.top(), body.width(), 24.0);
    label(ui, name, &clip.name, medium(12.5), accent(), Align2::CENTER_CENTER);
    let rows = Rect::from_min_max(pos2(body.left(), name.bottom()), body.max);
    panels::scroll(ui, rows, "clip", |ui| {
        let mut p = Rows::new(cx, ui, of.clone(), "clip");
        transport(&mut p, clip, l, c);
        source(&mut p, clip);
        if !clip.source.is(&["audio"]) {
            video(&mut p, clip);
        }
        let sound = clip.source.is(&["video", "audio"]) || clip.audio.path.is_some();
        if sound {
            p.section("Audio", "Audio");
            p.number(num("Volume", "volume", 0.0, 1.0, 1.0).still(), clip.volume);
            p.number(num("Pan", "audio.pan", -1.0, 1.0, 0.0), clip.audio.pan);
            if clip.source.is(&["video"]) {
                let f = p.on(|c: &mut Clip, v: bool| c.audio.muted = !v);
                p.check("Own sound", "play the sound of the video file", !clip.audio.muted, f);
            }
            if let Some(path) = &clip.audio.path {
                p.info("Sound file", path.rsplit('/').next().unwrap_or(path), DIM);
            }
        }
        if !clip.source.is(&["audio"]) {
            if !sound {
                p.section("Audio", "Audio");
            }
            sound_file(&mut p, clip);
        }
        let t = &clip.transform;
        panels::transform(&mut p, [t.scale, t.x, t.y, t.rotation], &t.extra, Some(t.opacity));
        if !clip.source.is(&["gen", "audio", "effect", "router"]) {
            let f = p.on(|c: &mut Clip, i: usize| c.transform.fit = K::FIT_MODES[i].into());
            p.seg("Auto Size", K::FIT_MODES, K::FIT_MODES.iter().position(|f| *f == t.fit).unwrap_or(3), "", f);
        }
        panels::own_dashboard(&mut p);
        if sound {
            effects::audio_list(&mut p, "Audio effects", &clip.audio_effects);
        }
        effects::list(&mut p, "Clip effects");
        p.ui.add_space(6.0);
        if p.buttons("", &[(Face::Text("Clear slot"), "clear", false)], "").is_some() {
            cx.edit(move |s| clear_slot(s, l, c));
        }
        p.ui.add_space(6.0);
    });
    effects::take(ui, cx, body, &of);
}

fn whole(n: Num<'_>) -> Num<'_> {
    n.step(1.0).shown(1.0, 0, "").still()
}

fn transport(p: &mut Rows, clip: &Clip, l: usize, c: usize) {
    let cx = p.cx;
    let (comp, rt) = (&cx.s.comp, &cx.s.rt);
    let at = M::playing_layer(rt, comp.deck, l, c);
    let playing = at.and_then(|i| rt.layers[i].playing.as_ref());
    let pos = playing.map_or(cx.st.preview_pos, |p| p.pos);
    p.section("Transport", "Transport");
    timeline(p, clip, at, pos);
    let play = [(Face::Back, "backward", clip.direction < 0), (Face::Pause, "pause", clip.direction == 0), (Face::Forward, "forward", clip.direction > 0), (Face::First, "restart", false), (Face::Stop, "stop", false)];
    match p.buttons("Play", &play, "Backward, pause, forward, restart, stop") {
        Some(3) => cx.act(move |s| done(M::trigger_now(&s.comp, &mut s.rt, l, c))),
        Some(4) => {
            if let Some(i) = at {
                cx.act(move |s| M::clear_layer(&s.comp, &mut s.rt, i));
            }
        }
        Some(i) => {
            let dir = i as i32 - 1;
            let set = p.on(move |c: &mut Clip, ()| c.direction = dir);
            cx.edit(move |s| {
                set(s, ());
                if let Some(p) = at.and_then(|i| s.rt.layers[i].playing.as_mut()).filter(|_| dir != 0) {
                    p.dir = dir;
                }
            });
        }
        None => {}
    }
    let f = p.on(|c: &mut Clip, v| c.play_mode = v);
    p.pick("Play Mode", K::PLAY_MODES, &clip.play_mode, "", f);
    let f = p.on(|c: &mut Clip, v| c.play_mode_away = v);
    p.pick("When re-triggered", K::PLAY_MODES_AWAY, &clip.play_mode_away, "", f);
    let kinds = ["Timeline", "BPM Sync", "SMPTE"];
    let f = p.on(move |c: &mut Clip, i: usize| c.transport = kinds[i].into());
    p.seg("Transport", &kinds, kinds.iter().position(|k| *k == clip.transport).unwrap_or(0), "", f);
    match &*clip.transport {
        "BPM Sync" => p.number(whole(num("Beats", "beats", 1.0, 64.0, 8.0)), clip.beats),
        "SMPTE" => {
            let start = clip.smpte_offset.unwrap_or(0.0);
            if let Some(mut r) = p.line("Starts at", 23.0) {
                if p.end_button(&mut r, "Now", "Use the timecode coming in right now") {
                    let now = rt.timecode.map_or(0.0, |t| t.time.floor());
                    p.edit(move |c: &mut Clip| c.smpte_offset = Some(now));
                }
                let f = p.on(|c: &mut Clip, v: f64| c.smpte_offset = Some(v.max(0.0)));
                cx.field(p.ui, &p.name("Starts at"), cut_left(&mut r, 58.0), start, &format!("{start}"), font(12.0), INSET, "Click to type", f);
                label(p.ui, r, &format!("s = {}", clock(start)), font(11.5), DIM, Align2::LEFT_CENTER);
            }
            match rt.timecode.filter(|t| t.running) {
                Some(t) => p.hint(&format!("Timecode in: {}", clock(t.time)), DIM),
                None => p.hint("No timecode coming in.", DIM),
            }
        }
        _ => {
            p.number(num("Speed", "speed", 0.0, K::CLIP_SPEED_MAX, 1.0), clip.speed);
            if !clip.source.is(&["video", "audio", "sequence"]) {
                p.number(num("Duration", "duration", 0.5, 60.0, K::GEN_DURATION).step(0.5).shown(1.0, 1, " s").still(), clip.duration);
            }
        }
    }
    cues(p, clip, l, c, at, pos);
    let list = K::BEATLOOP_BEATS.iter().map(|b| anim::beats(*b)).collect::<Vec<_>>();
    if let Some(mut r) = p.line("BeatLoopr", 23.0) {
        let on = clip.beat_loop.on;
        if cx.button(p.ui, &p.name("BeatLoopr"), cut_left(&mut r, 44.0), Face::Text("Loop"), Look::new(4.8).on(on, accent()), "Repeat the last beats") {
            p.edit(move |c: &mut Clip| c.beat_loop.on = !on);
        }
        let now = K::BEATLOOP_BEATS.iter().position(|b| *b == clip.beat_loop.beats).map_or("", |i| &list[i]);
        if let Some(i) = cx.choose(p.ui, &p.name("BeatLoopr beats"), r, &list.iter().map(|s| &**s).collect::<Vec<_>>(), now, 12.0, "") {
            p.edit(move |c: &mut Clip| c.beat_loop.beats = K::BEATLOOP_BEATS[i]);
        }
    }

    p.section("Triggering", "Triggering");
    let f = p.on(|c: &mut Clip, v| c.trigger_style = v);
    p.pick("Trigger Style", K::CLIP_TRIGGER_STYLES, &clip.trigger_style, "", f);
    let or_comp = |list: &[&'static str]| std::iter::once("Composition Determined").chain(list.iter().copied()).collect::<Vec<_>>();
    let snaps: Vec<&'static str> = K::BEAT_SNAPS.iter().map(|b| b.0).collect();
    let f = p.on(|c: &mut Clip, v| c.beat_snap = v);
    p.pick("Beat Snap", &or_comp(&snaps), &clip.beat_snap, "", f);
    let f = p.on(|c: &mut Clip, v| c.target = v);
    p.pick("Clip Target", &or_comp(K::CLIP_TARGETS), if clip.target.is_empty() { "Composition Determined" } else { &clip.target }, "", f);
    let f = p.on(|c: &mut Clip, v| c.column_trigger = v);
    p.pick("Column Trigger", K::CLIP_COLUMN_TRIGGER, &clip.column_trigger, "", f);
    let f = p.on(|c: &mut Clip, v| c.fader_start = v);
    p.check("Fader Start", "restart when the layer is faded up", clip.fader_start, f);
    start::line(p, clip);
    let f = p.on(|c: &mut Clip, v| c.autopilot_action = v);
    p.pick("Autopilot", K::CLIP_AUTOPILOT_ACTIONS, &clip.autopilot_action, "", f);
    if clip.autopilot_action == "Play Specific Clip" {
        let others: Vec<&Clip> = (0..comp.columns.len()).filter_map(|c| M::clip_at(comp, comp.deck, l, c)).filter(|o| o.id != clip.id).collect();
        let ids: Vec<String> = others.iter().map(|c| c.id.clone()).collect();
        let now = ids.iter().position(|i| Some(i) == clip.autopilot_clip_id.as_ref());
        let names: Vec<&str> = others.iter().map(|c| &*c.name).collect();
        let f = p.on(move |c: &mut Clip, i: usize| c.autopilot_clip_id = Some(ids[i].clone()));
        p.pick_nth("Then play", &names, now.unwrap_or(usize::MAX), "The clip that follows this one", f);
    }
    let id = clip.id.clone();
    p.number_with(whole(num("Autopilot loops", "", 1.0, 16.0, K::AUTOPILOT_LOOPS_DEFAULT)), clip.autopilot_loops, move |s, v| {
        if let Some(c) = Clip::find(&mut s.comp, &id) {
            c.autopilot_loops = v;
        }
    });
}

/// Where the clip is, its in and out points and its cue points. `at`: the layer that plays it.
fn timeline(p: &mut Rows, clip: &Clip, at: Option<usize>, pos: f64) {
    let cx = p.cx;
    let Some(r) = p.room(42.0) else { return };
    let r = Rect::from_min_max(pos2(r.left() + 8.0, r.top() + 4.0), pos2(r.right(), r.bottom() - 4.0));
    let ui = &mut *p.ui;
    let x = |k: f64| r.left() + r.width() * k as f32;
    let k = |m: egui::Pos2| f64::from(((m.x - r.left()) / r.width()).clamp(0.0, 1.0));
    let held = |res: &egui::Response| res.interact_pointer_pos().filter(|_| res.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down())).map(k);
    let res = cx.area(ui, "clip:timeline", r, Sense::click_and_drag()).on_hover_text("Click or drag to move through the clip, drag the ends to set the in and out points");
    let (from, to) = (clip.in_point, clip.out_point);
    if let Some(v) = held(&res) {
        cx.state(move |s, st| match at.and_then(|i| s.rt.layers[i].playing.as_mut()) {
            Some(p) => p.pos = v.clamp(from, to),
            None => st.preview_pos = v,
        });
    }
    fill(ui, r, INSET);
    fill(ui, Rect::from_min_max(pos2(x(from), r.top()), pos2(x(to), r.bottom())), TEAL);
    for v in clip.cues.iter().flatten() {
        fill(ui, rect(x(*v) - 1.0, r.top(), 2.0, r.height()), YELLOW);
    }
    let seconds = M::clip_duration(clip, &cx.s.comp, cx.files.get(clip.source.str("path")).and_then(|f| f.as_ref()).map(|f| f.duration));
    label(ui, r, &format!("{:.2} / {seconds:.2} s", pos * seconds), font(11.5), TEXT, Align2::CENTER_CENTER);
    fill(ui, rect(x(pos.clamp(0.0, 1.0)) - 1.0, r.top(), 2.0, r.height()), accent());
    for (name, v) in [("clip:in", from), ("clip:out", to)] {
        let h = rect((x(v) - 4.0).clamp(r.left(), r.right() - 8.0), r.top(), 8.0, r.height());
        let res = cx.area(ui, name, h, Sense::click_and_drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
        fill(ui, Rect::from_center_size(h.center(), vec2(3.0, h.height())), if res.hovered() || res.dragged() { TEXT } else { DIM });
        if pressed(ui, &res) {
            cx.edit(|_| ());
        }
        if let Some(v) = held(&res) {
            let (id, first) = (clip.id.clone(), name == "clip:in");
            cx.act(move |s| {
                if let Some(c) = Clip::find(&mut s.comp, &id) {
                    if first {
                        c.in_point = v.min(c.out_point - 0.01).max(0.0);
                    } else {
                        c.out_point = v.max(c.in_point + 0.01).min(1.0);
                    }
                }
            });
        }
    }
}

fn cues(p: &mut Rows, clip: &Clip, l: usize, c: usize, at: Option<usize>, pos: f64) {
    let cx = p.cx;
    let Some(mut r) = p.line("Cue Points", 23.0) else { return };
    let w = (r.width() / clip.cues.len().max(1) as f32 - 2.0).min(44.0);
    for (i, v) in clip.cues.iter().enumerate() {
        let both = cut_left(&mut r, w);
        let (set, go) = both.split_left_right_at_fraction(0.42);
        if cx.button(p.ui, &format!("clip:cue:{i}:set"), set, Face::Down, Look { fg: DIM, ..Look::new(2.8) }, &format!("Set cue point {}", i + 1)) {
            p.edit(move |c: &mut Clip| c.cues[i] = Some(pos));
        }
        let look = if v.is_some() { Look { fg: YELLOW, ..Look::new(4.8) } } else { Look { fg: FAINT, ..Look::new(4.8) } };
        let res = cx.button_response(p.ui, &format!("clip:cue:{i}"), go, Face::Text(&(i + 1).to_string()), look, if v.is_some() { "Jump to the cue point, right-click to remove it" } else { "Set this cue point first" });
        if let (true, Some(v)) = (res.clicked(), *v) {
            cx.act(move |s| {
                if at.is_none() {
                    M::trigger_now(&s.comp, &mut s.rt, l, c);
                }
                if let Some(i) = M::playing_layer(&s.rt, s.comp.deck, l, c) {
                    s.rt.layers[i].playing.iter_mut().for_each(|p| p.pos = v);
                }
            });
        }
        if res.secondary_clicked() && v.is_some() {
            p.edit(move |c: &mut Clip| c.cues[i] = None);
        }
    }
}

/// A sound that plays along with the picture.
fn sound_file(p: &mut Rows, clip: &Clip) {
    let has = clip.audio.path.is_some();
    let list = [(Face::Text(if has { "Replace…" } else { "Add sound file…" }), "file", false), (Face::Text("Remove"), "remove", false)];
    match p.buttons("", &list[..if has { 2 } else { 1 }], "") {
        Some(0) => {
            let i = media::Item { clip: clip.id.clone(), name: format!("{} (sound)", clip.name), path: String::new(), kind: "sound" };
            p.cx.state(move |_, st| media::replace(st, i));
        }
        Some(_) => p.edit(|c: &mut Clip| c.audio.path = None),
        None => {}
    }
}

/// Replace the file, show it, or try it again when it couldn't be played.
fn file(p: &mut Rows, clip: &Clip) {
    let Some(i) = media::of(clip) else { return };
    let bad = matches!(p.cx.files.get(&i.path), Some(None));
    let list = [(Face::Text("Replace…"), "replace", false), (Face::Text("Show"), "show", false), (Face::Text("Try again"), "again", false)];
    match p.buttons("", &list[..if bad { 3 } else { 2 }], "") {
        Some(0) => p.cx.state(move |_, st| media::replace(st, i)),
        Some(1) => media::show_file(p.cx, &i.path),
        Some(_) => p.cx.state(move |_, st| media::again(st, [i.path])),
        None => {}
    }
}

pub fn kind(clip: &Clip) -> &'static str {
    match clip.source.str("type") {
        "gen" => "Generator",
        "video" => "Video file",
        "image" => "Image file",
        "audio" => "Audio file",
        "text" => "Text",
        "sequence" => "Image sequence",
        "router" => "Router",
        "camera" => "Live input",
        _ => "Effect clip",
    }
}

fn source(p: &mut Rows, clip: &Clip) {
    let (cx, s) = (p.cx, &clip.source);
    let comp = &cx.s.comp;
    let r = p.section("Source", "Source");
    label(p.ui, r, kind(clip), font(12.0), DIM, Align2::RIGHT_CENTER);
    let f = p.on(|c: &mut Clip, v| c.name = v);
    p.text("Name", &clip.name, 1, f);
    let last = |path: &str, n: usize| path.rsplit('/').take(n).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("/");
    match s.str("type") {
        "gen" => {
            let f = p.on(|c: &mut Clip, v: String| c.source.set("gen", v));
            p.pick("Generator", K::GENERATORS, s.str("gen"), "", f);
            p.number(num("Colour", "source.hue", 0.0, 1.0, 0.0).still(), s.num("hue").unwrap_or(0.0));
            p.number(num("Scale", "source.scale", 0.25, 4.0, 1.0).still(), s.num("scale").unwrap_or(1.0));
        }
        "text" => words(p, clip),
        "effect" => p.hint("An effect clip has no picture. While it plays, its effects (below) act on every layer underneath, mixed in by this layer's fader.", DIM),
        "router" => {
            let layers = comp.layers.iter().enumerate().map(|(i, l)| ("layer", l.id.clone(), format!("Layer: {}", M::layer_name(comp, i))));
            let all: Vec<_> = layers.chain(comp.groups.iter().map(|g| ("group", g.id.clone(), format!("Group: {}", g.name)))).collect();
            let now = all.iter().position(|(k, id, _)| s.str(k) == id).unwrap_or(usize::MAX);
            let names: Vec<String> = all.iter().map(|a| a.2.clone()).collect();
            let f = p.on(move |c: &mut Clip, i: usize| {
                c.source.0.remove("layer");
                c.source.0.remove("group");
                c.source.set(all[i].0, all[i].1.clone());
            });
            p.pick_nth("Input", &names.iter().map(|n| &**n).collect::<Vec<_>>(), now, "The layer or group whose picture this clip shows", f);
        }
        "camera" => match s.str("label").strip_prefix(crate::camera::WINDOW) {
            Some(w) => {
                p.info("Window", w, DIM);
                p.number(num("Cut off top", "source.top", 0.0, 0.5, 0.0).shown(100.0, 1, " %").still().tip("Leaves out the title and address bar of a browser"), s.num("top").unwrap_or(0.0));
                p.hint("Don't minimise the window, and leave a part of it in sight: browsers stop drawing when they are fully covered.", DIM);
            }
            None if s.str("label").starts_with(crate::camera::LINK) => {
                let link = s.str("label").trim_start_matches(crate::camera::LINK).to_string();
                p.info("Link", &link, DIM);
                if let Some(i) = p.buttons("Page", &[(Face::Text("Show page"), "show", false), (Face::Text("Hide page"), "hide", false)], "To sign in, answer a question or skip an advertisement. What is on the page is in the picture.") {
                    crate::camera::show_page(&link, i == 0);
                }
                // the clips of one link share its page, so they share this too
                let label = s.str("label").to_string();
                let on = s.0.get("muted").and_then(|m| m.as_bool()) != Some(true);
                p.check("Sound", "play the sound too, not only the picture", on, move |s, on| {
                    let decks = s.comp.decks.iter_mut().flat_map(|d| d.clips.iter_mut().flatten().flatten());
                    for c in decks.chain(s.comp.persistent.iter_mut().map(|p| &mut p.clip)).filter(|c| c.source.str("label") == label) {
                        c.source.set("muted", !on);
                    }
                });
                p.hint("Its sound goes straight to the Mac's output, without the sound effects. It needs the internet while it plays.", DIM);
            }
            None => p.info("Device", if s.str("label").is_empty() { "Camera" } else { s.str("label") }, DIM),
        },
        "sequence" => {
            let n = s.0.get("files").and_then(|f| f.as_array()).map_or(0, |f| f.len());
            p.info("Folder", &format!("{}, {n} pictures", last(s.str("dir"), 1)), DIM);
            p.number(num("Frame rate", "source.fps", 1.0, 60.0, 25.0).step(1.0).shown(1.0, 0, " fps").still(), s.num("fps").unwrap_or(25.0));
        }
        _ => {
            p.info("File", &last(s.str("path"), 2), DIM);
            match cx.files.get(s.str("path")) {
                Some(Some(i)) if i.how == "sound" => p.info("Info", &format!("{:.2} s", i.duration), DIM),
                Some(Some(i)) if i.how == "picture" => p.info("Info", &format!("{} × {}", i.width, i.height), DIM),
                Some(Some(i)) => {
                    p.info("Info", &format!("{} × {}, {:.2} s, {} fps", i.width, i.height, i.duration, (i.fps * 100.0).round() / 100.0), DIM);
                    p.info("Format", if i.how == "dxv" { "DXV" } else { "Played through ffmpeg" }, DIM);
                }
                Some(None) => p.hint("This file can't be played.", RED),
                None => {}
            }
        }
    }
    file(p, clip);
}

/// Text Block and Text Animator: Arena's own parameter names and ranges (MECHANICS.md "Text").
fn words(p: &mut Rows, clip: &Clip) {
    let (cx, s) = (p.cx, &clip.source);
    let animator = s.str("kind") == "animator";
    let set = |p: &Rows, k: &'static str| p.on(move |c: &mut Clip, v: String| c.source.set(k, v));
    let nth = |p: &Rows, k: &'static str| p.on(move |c: &mut Clip, v: usize| c.source.set(k, v));
    let index = |k: &str| s.num(k).unwrap_or(0.0) as usize;
    let or = |k: &str, d: &'static str| if s.str(k).is_empty() { d.to_string() } else { s.str(k).to_string() };
    let number = |p: &mut Rows, n: Num<'_>, k: &str, rest: f64| p.number(n, s.num(k).unwrap_or(rest));

    let f = p.on(|c: &mut Clip, i: usize| {
        let kind = ["block", "animator"][i];
        let mut new = text::new_source(kind);
        new.0.extend(c.source.0.clone());
        new.set("kind", kind);
        c.source = new;
        if matches!(&*c.name, "Text Block" | "Text Animator") {
            c.name = ["Text Block", "Text Animator"][i].into();
        }
    });
    p.seg("Kind", &["Text Block", "Text Animator"], usize::from(animator), "", f);
    let f = set(p, "text");
    p.text("Text", s.str("text"), 3, f);
    let (f, font) = (set(p, "font"), or("font", K::TEXT_FONT_DEFAULT));
    p.pick("Font", &effects::fonts(&font), &font, "", f);
    let f = set(p, "style");
    p.pick("Style", K::TEXT_STYLES, &or("style", "Regular"), "", f);
    let f = set(p, "color");
    p.colour("Color", &or("color", "#ffffff"), f);
    number(p, num("Size", "source.size", K::TEXT_SIZE_MIN, K::TEXT_SIZE_MAX, K::TEXT_SIZE_DEFAULT), "size", K::TEXT_SIZE_DEFAULT);
    let f = nth(p, "align");
    p.seg("Alignment", K::TEXT_ALIGNS, index("align"), "", f);
    if !animator {
        let f = nth(p, "valign");
        p.seg("Vertical", K::TEXT_VALIGNS, index("valign"), "", f);
    }
    let px = |n: Num<'static>| n.step(1.0).shown(1.0, 0, " px");
    number(p, px(num("Position X", "source.posX", -1920.0, 1920.0, 0.0)), "posX", 0.0);
    number(p, px(num("Position Y", "source.posY", -1080.0, 1080.0, 0.0)), "posY", 0.0);
    number(p, num("Spacing X", "source.spacingX", K::TEXT_SPACING_MIN, K::TEXT_SPACING_MAX, 0.0).step(1.0), "spacingX", 0.0);
    number(p, num("Spacing Y", "source.spacingY", K::TEXT_SPACING_MIN, K::TEXT_SPACING_MAX, 0.0).step(1.0), "spacingY", 0.0);
    number(p, num("Outline Width", "source.outlineWidth", 0.0, 1.0, 0.0), "outlineWidth", 0.0);
    let f = set(p, "outlineColor");
    p.colour("Outline Color", &or("outlineColor", "#000000"), f);
    number(p, num("Glow In", "source.glowIn", 0.0, 1.0, 0.0), "glowIn", 0.0);
    number(p, num("Glow Out", "source.glowOut", 0.0, 1.0, 0.0), "glowOut", 0.0);
    if !animator {
        return number(p, num("Opacity", "source.opacity", 0.0, 1.0, 1.0), "opacity", 1.0);
    }

    let mut r = p.section("Text animation", "Text animation");
    if let Some(i) = cx.choose(p.ui, &p.name("presets"), cut_right(&mut r, 90.0), text::PRESETS, "Presets", 11.5, "Settings and animations from ready-made text animations") {
        p.edit(move |c: &mut Clip| text::apply_preset(c, text::PRESETS[i]));
    }
    p.hint("Every character, line or word (Range) gets the settings below on its own. With Animated on, each next one starts Delay later, in the chosen Order.", DIM);
    let lines = s.str("text").split('\n').count() as f64;
    number(p, num("Text Line", "source.line", 0.0, lines, 0.0).step(1.0).shown(1.0, 0, "").tip("Animate this to step through the lines of the text, one at a time"), "line", 0.0);
    let f = p.on(|c: &mut Clip, v: bool| c.source.set("animated", v));
    p.check("Animated", "one after another", s.0.get("animated").and_then(|v| v.as_bool()).unwrap_or(false), f);
    let f = nth(p, "range");
    p.pick_nth("Range", K::TEXT_RANGES, index("range"), "", f);
    let f = nth(p, "order");
    p.pick_nth("Order", K::TEXT_ORDERS, index("order"), "", f);
    number(p, num("Delay", "source.delay", 0.0, K::TEXT_DELAY_MAX, K::TEXT_DELAY_DEFAULT).step(1.0).shown(1.0, 0, " ms").still(), "delay", K::TEXT_DELAY_DEFAULT);
    number(p, num("Opacity", "source.opacity", 0.0, 1.0, 1.0), "opacity", 1.0);
    number(p, num("Scale", "source.scale", 0.0, K::TEXT_SCALE_MAX, 1.0), "scale", 1.0);
    number(p, px(num("Animated X", "source.aPosX", -1920.0, 1920.0, 0.0)), "aPosX", 0.0);
    number(p, px(num("Animated Y", "source.aPosY", -1080.0, 1080.0, 0.0)), "aPosY", 0.0);
    let pi = std::f64::consts::PI;
    number(p, num("Rotation", "source.rotation", -pi, pi, 0.0).shown(180.0 / pi, 0, "°"), "rotation", 0.0);
    number(p, px(num("Anchor X", "source.anchorX", -1920.0, 1920.0, 0.0)), "anchorX", 0.0);
    number(p, px(num("Anchor Y", "source.anchorY", -1080.0, 1080.0, 0.0)), "anchorY", 0.0);
}

fn video(p: &mut Rows, clip: &Clip) {
    let v = &clip.video;
    p.section("Video", "Video");
    if let Some(i) = p.buttons("Channels", &[("R", v.r), ("G", v.g), ("B", v.b), ("A", v.a)].map(|(t, on)| (Face::Text(t), t, on)), "Red, green, blue, and transparency (off: opaque)") {
        p.edit(move |c: &mut Clip| {
            let v = &mut c.video;
            let on = [&mut v.r, &mut v.g, &mut v.b, &mut v.a].into_iter().nth(i).expect("four channels");
            *on = !*on;
        });
    }
    let id = clip.id.clone();
    p.pair("Width / Height", (v.width, v.height), (0.0, 16384.0), "0 = automatic", move |s, i, v| {
        if let Some(c) = Clip::find(&mut s.comp, &id) {
            *(if i == 0 { &mut c.video.width } else { &mut c.video.height }) = v;
        }
    });
    let blends: Vec<&str> = std::iter::once("Layer Determined").chain(K::BLENDS.iter().copied()).collect();
    let f = p.on(|c: &mut Clip, v| c.video.blend = v);
    p.pick("Blend Mode", &blends, &v.blend, "Overrides the layer's blend mode while this clip plays", f);
    if clip.source.is(&["video", "image", "sequence"]) {
        let f = p.on(|c: &mut Clip, v| c.video.alpha_type = v);
        p.pick("Alpha Type", K::ALPHA_TYPES, &v.alpha_type, "A halo around the edges? Try the other setting.", f);
    }
}
