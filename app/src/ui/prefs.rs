//! Preferences. They are saved by themselves.
use super::rows::*;
use super::show::Ask;
use super::*;
use crate::rules::constants as K;
use egui::vec2;

const TABS: [&str; 9] = ["General", "Video", "Audio", "MIDI", "OSC", "DMX", "Timecode", "Defaults", "Interface"];

pub fn window(ui: &Ui, cx: &Cx) {
    menu::window(ui, cx, "Preferences", vec2(700.0, 420.0), |ui, r| {
        let w = r.width() / TABS.len() as f32;
        for (i, name) in TABS.into_iter().enumerate() {
            if panels::tab(ui, cx, &format!("prefs:{name}"), rect(r.left() + i as f32 * w, r.top(), w - 1.0, 24.0), name, i == cx.st.prefs) {
                cx.state(move |_, st| st.prefs = i);
            }
        }
        let body = Rect::from_min_max(egui::pos2(r.left(), r.top() + 26.0), r.max);
        // a preference isn't a step to undo in the show
        cx.steps.set(Steps::None);
        panels::scroll(ui, body, TABS[cx.st.prefs], |ui| {
            let mut p = Rows::new(cx, ui, Of::Comp, "prefs");
            [general, video, audio, midi, osc, dmx, timecode, defaults, interface][cx.st.prefs](&mut p);
        });
        cx.steps.set(Steps::Show);
    });
}

fn general(p: &mut Rows) {
    let s = &p.cx.s.settings;
    p.section("Starting and saving", "Starting and saving");
    p.check("Reopen", "open the last composition when the app starts", s.reopen_last, |s, v| s.settings.reopen_last = v);
    p.check("Autosave", "keep unsaved work every 30 seconds and bring it back after a crash", s.autosave, |s, v| s.settings.autosave = v);
    p.section("Folders", "Folders");
    let dir = |what: &str| p.cx.st.store.dir.as_ref().map_or("Nothing is saved in a check run".into(), |d| d.join(what).display().to_string());
    let (shows, prefs, movies) = (dir("Compositions"), dir("Preferences"), dir("Recorded"));
    p.info("Compositions", &shows, DIM);
    p.info("Preferences", &prefs, DIM);
    p.info("Recordings", &movies, DIM);
}

fn video(p: &mut Rows) {
    let (s, c) = (&p.cx.s.settings, &p.cx.s.comp);
    p.section("Rendering", "Rendering");
    let full = format!("Full ({} × {})", c.width, c.height);
    p.pick_nth("Render size", &[&full, "Half (faster)"], usize::from(s.render_scale == "Half"), "", |s, i| s.settings.render_scale = ["Full", "Half"][i].into());
    p.check("Transparency grid", "squares behind the preview", s.checker, |s, v| s.settings.checker = v);
    p.hint("Frame rate and bit depth belong to the composition: see the Composition panel.", DIM);
}

fn audio(p: &mut Rows) {
    let s = &p.cx.s.settings;
    p.section("Sound", "Sound");
    p.check("Enable", "hear the clips", s.audio, |s, v| s.settings.audio = v);
    p.check("Record sound", "record the sound of the mix with the picture", s.record_audio, |s, v| s.settings.record_audio = v);
    p.hint("The sound goes to the output that is chosen in the settings of this computer, and follows when you choose another one there.", DIM);
}

/// Whole numbers to type.
fn whole(p: &mut Rows, name: &str, list: &[(&str, u16, (f64, f64))], set: impl Fn(&mut Session, usize, u16) + Clone + 'static) {
    let Some(mut r) = p.line(name, LINE) else { return };
    for (i, (what, v, (min, max))) in list.iter().copied().enumerate() {
        let set = set.clone();
        p.cx.field(p.ui, &p.name(&format!("{name}={what}")), cut_left(&mut r, 60.0), v.into(), &v.to_string(), font(12.0), INSET, what, move |s, v| set(s, i, v.round().clamp(min, max) as u16));
    }
}

const PORTS: (f64, f64) = (1024.0, 65535.0);

fn heard(p: &mut Rows, what: &str, none: &str) {
    p.hint(&if what.is_empty() { none.into() } else { format!("Last message: {what}") }, if what.is_empty() { DIM } else { accent() });
}

fn midi(p: &mut Rows) {
    let (s, seen) = (&p.cx.s.settings, &p.cx.seen);
    p.section("MIDI devices", "MIDI devices");
    if seen.ports.is_empty() {
        p.hint("No MIDI device is connected. Plug one in: it is picked up within a couple of seconds.", DIM);
    } else {
        p.hint(&seen.ports.join(" · "), TEXT);
        heard(p, &seen.midi, "No MIDI message received yet.");
    }
    p.hint("Every device is used, for input and for the lights of its pads. Shortcuts › Edit MIDI shortcuts gives its controls something to do.", DIM);
    p.section("MIDI Clock", "MIDI Clock");
    p.check("Clock input", "follow the BPM of another device or app", s.midi.clock, |s, v| s.settings.midi.clock = v);
    let ways = ["Start/Stop", "Switch to Manual"];
    p.pick("On Clock Stop", &ways, if s.midi.clock_stop.is_empty() { ways[0] } else { &s.midi.clock_stop }, "Start/Stop: the beat stops with the master. Switch to Manual: it keeps running.", |s, v| s.settings.midi.clock_stop = v);
}

fn osc(p: &mut Rows) {
    let (o, seen) = (&p.cx.s.settings.osc, &p.cx.seen);
    p.section("OSC Input", "OSC Input");
    p.check("Enable", "listen for OSC messages", o.input, |s, v| s.settings.osc.input = v);
    whole(p, "Port", &[("Port", o.in_port, PORTS)], |s, _, v| s.settings.osc.in_port = v);
    heard(p, &seen.osc, "No OSC message received yet.");
    p.hint("Arena's addresses work as they are, for example /composition/layers/1/clips/1/connect or /composition/master. Others can be learned: Shortcuts › Edit OSC shortcuts.", DIM);
    p.section("OSC Output", "OSC Output");
    p.check("Enable", "send faders, buttons and clips when they change", o.output, |s, v| s.settings.osc.output = v);
    p.text("Send to", &o.out_host, 1, |s, v| s.settings.osc.out_host = v);
    whole(p, "Port", &[("Port", o.out_port, PORTS)], |s, _, v| s.settings.osc.out_port = v);
}

fn dmx(p: &mut Rows) {
    let (d, seen) = (&p.cx.s.settings.dmx, &p.cx.seen);
    p.section("DMX Input (Art-Net)", "DMX Input");
    p.check("Enable", "play the mixer from a lighting desk", d.input, |s, v| s.settings.dmx.input = v);
    let four = (0.0, 15.0);
    whole(p, "Subnet / Universe", &[("Subnet", d.universe >> 4 & 15, four), ("Universe", d.universe & 15, four)], |s, i, v| {
        let u = &mut s.settings.dmx.universe;
        *u = if i == 0 { *u & !0xf0 | v << 4 } else { *u & !0xf | v };
    });
    heard(p, &seen.dmx, "No DMX received yet.");
    p.section("DMX Output (Art-Net)", "DMX Output");
    p.check("Enable", "send colours to the lights of a Lumiverse", d.output, |s, v| s.settings.dmx.output = v);
    p.text("Send to", &d.host, 1, |s, v| s.settings.dmx.host = v);
    p.hint("The address of the Art-Net device, or nothing for the whole network. Lights are placed in Output › Advanced…, on a Lumiverse.", DIM);
    p.section("About DMX", "About DMX");
    p.hint("Shortcuts › Edit DMX shortcuts gives the channels something to do. The desk and this computer have to be on the same network (Art-Net, UDP port 6454).", DIM);
}

fn timecode(p: &mut Rows) {
    let (t, seen) = (&p.cx.s.settings.timecode, &p.cx.seen);
    p.section("SMPTE timecode", "SMPTE timecode");
    p.check("Enable", "read LTC from the sound input (asks for the microphone)", t.on, |s, v| s.settings.timecode.on = v);
    let rates = [24.0, 25.0, 30.0];
    p.pick_nth("Frame rate", &["24 fps", "25 fps", "30 fps / 29.97 drop frame"], rates.iter().position(|r| *r == t.fps).unwrap_or(1), "", move |s, i| s.settings.timecode.fps = rates[i]);
    p.check("Test signal", "a timecode made here, from 01:00:00:00, instead of the input", t.test, |s, v| s.settings.timecode.test = v);
    match p.cx.s.rt.timecode.filter(|t| t.running) {
        Some(t) => p.hint(&format!("Receiving {}", clock(t.time)), accent()),
        None if seen.timecode.is_empty() => p.hint("No timecode is coming in.", DIM),
        None => p.hint(&seen.timecode, RED),
    }
    p.hint("Set the Transport of a clip to SMPTE and give it the timecode at which it starts. When the timecode stops, the clip waits.", DIM);
}

fn defaults(p: &mut Rows) {
    let s = &p.cx.s.settings;
    p.section("New layers", "New layers");
    let blend = s.layers.default_blend.clone().unwrap_or_else(|| K::DEFAULT_LAYER_BLEND.into());
    p.pick("Blend Mode", K::BLENDS, &blend, "", |s, v| s.settings.layers.default_blend = Some(v));
    p.number_with(num("Transition", "", 0.0, K::TRANSITION_MAX, 0.0).step(0.1).shown(1.0, 1, " s").still(), s.layers.default_transition.unwrap_or(0.0), |s, v| s.settings.layers.default_transition = Some(v));
    if p.buttons("", &[(Face::Text("Apply to current layers"), "apply", false)], "").is_some() {
        let cx = p.cx;
        cx.state(|s, st| {
            st.remember(s);
            let d = s.settings.layers.clone();
            for l in &mut s.comp.layers {
                l.blend = d.default_blend.clone().unwrap_or_else(|| K::DEFAULT_LAYER_BLEND.into());
                l.transition.duration = d.default_transition.unwrap_or(0.0);
            }
        });
    }
    p.section("New clips", "New clips");
    p.pick("Transport", &["Timeline", "BPM Sync"], &s.default_transport, "", |s, v| s.settings.default_transport = v);
    p.pick("Play Mode", K::PLAY_MODES, &s.default_play_mode, "", |s, v| s.settings.default_play_mode = v);
    let snaps: Vec<&str> = std::iter::once("Composition Determined").chain(K::BEAT_SNAPS.iter().map(|b| b.0)).collect();
    p.pick("Beat Snap", &snaps, &s.default_beat_snap, "", |s, v| s.settings.default_beat_snap = v);
    p.pick("Trigger Style", K::CLIP_TRIGGER_STYLES, &s.default_trigger_style, "", |s, v| s.settings.default_trigger_style = v);
    p.number_with(num("Speed", "", 0.0, K::CLIP_SPEED_MAX, 1.0).still().tip("Of new generators"), s.default_clip_speed, |s, v| s.settings.default_clip_speed = v);
    p.section("Tempo", "Tempo");
    p.number_with(num("Nudge Range", "", 0.0, 50.0, K::NUDGE_RANGE_DEFAULT).step(0.5).shown(1.0, 1, " %").still().tip("How far the nudge buttons shift the BPM while you hold them"), s.nudge_range, |s, v| s.settings.nudge_range = v);
}

fn interface(p: &mut Rows) {
    let s = &p.cx.s.settings;
    p.section("Interface", "Interface");
    p.colour("Primary Color", &s.primary, |s, v| s.settings.primary = v);
    let sizes = ["80 %", "90 %", "100 %", "110 %", "120 %", "130 %", "140 %"];
    p.pick_nth("Interface size", &sizes, ((s.ui_scale - 0.8) * 10.0).round() as usize, "", |s, i| s.settings.ui_scale = 0.8 + i as f64 / 10.0);
    p.number_with(num("Clip size", "", 0.6, 2.0, 1.0).step(0.1).shown(100.0, 0, " %").still(), s.clip_scale, |s, v| s.settings.clip_scale = v);
    p.check("Crossfader", "show it below the grid", s.show_crossfader, |s, v| s.settings.show_crossfader = v);
    p.check("Transition", "show the fade time on each layer", s.show_transition, |s, v| s.settings.show_transition = v);
    p.check("Transport", "show play direction and play mode on each layer", s.show_layer_transport, |s, v| s.settings.show_layer_transport = v);
    if p.buttons("", &[(Face::Text("Reset all preferences…"), "reset", false)], "").is_some() {
        p.cx.state(|_, st| {
            st.ask = Some(Ask {
                title: "Reset all preferences?".into(),
                lines: vec!["Everything here goes back to how it was at first. Shortcuts and presets are kept.".into()],
                buttons: vec![("Cancel", Box::new(|_, _| ())), ("Reset", Box::new(|s, _| s.settings.reset()))],
            });
        });
    }
}
