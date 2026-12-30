//! Text sources: Text Block (a still block of text) and Text Animator (text whose characters, lines or words
//! move one after another). Settings, presets and older files only; see MECHANICS.md "Text".
use super::anim::Anim;
use super::constants as K;
use super::envelope::Envelope;
use super::types::{object, Clip, Source};
use super::round;
use serde_json::{json, Value};

/// A new text source. kind: "block" (Text Block) or "animator" (Text Animator).
pub fn new_source(kind: &str) -> Source {
    let block = kind == "block";
    let mut s = Source::new(json!({
        "type": "text", "kind": kind, "text": "Arena Mixer", "font": K::TEXT_FONT_DEFAULT, "style": if block { "Bold" } else { "Regular" },
        "color": "#ffffff", "size": K::TEXT_SIZE_DEFAULT, "align": 0, "valign": 0, "posX": 0, "posY": 0, "spacingX": 0, "spacingY": 0,
        "outlineWidth": 0, "outlineColor": "#000000", "glowIn": 0, "glowOut": 0, "opacity": 1,
    }));
    if !block {
        s.0.extend(object(animator_defaults()));
    }
    s
}

fn animator_defaults() -> Value {
    json!({ "animated": false, "range": 0, "order": 0, "delay": K::TEXT_DELAY_DEFAULT, "scale": 1, "aPosX": 0, "aPosY": 0, "rotation": 0, "anchorX": 0, "anchorY": 0 })
}

/// Arena's conversion of text settings saved by older versions (functions 0x1010d6620 and 0x1010d8194, run while a
/// file loads): Spacing Y is kept at most 200 and scaled by 0.65625 (below -144 it becomes -100), and Position Y moves
/// by -(new spacing / 100) x 72 x Size so the text stays put; Outline Width is scaled by 0.53125 and Glow In / Glow Out
/// become 0.53125 x glow x ((1 - old outline) + 0.53125 x new outline).
pub fn upgrade_old_settings(s: &mut Source) {
    let spacing = s.num("spacingY").unwrap_or(0.0);
    if spacing != 0.0 {
        let sp = if spacing < -144.0 { -100.0 } else { spacing.min(200.0) * 0.65625 };
        let y = s.num("posY").unwrap_or(0.0) + (sp / -100.0) * K::TEXT_PX_PER_SIZE * s.num("size").unwrap_or(1.0);
        s.set("spacingY", sp);
        s.set("posY", y);
    }
    let old = s.num("outlineWidth").unwrap_or(0.0);
    let outline = old * 0.53125;
    s.set("outlineWidth", outline);
    for k in ["glowIn", "glowOut"] {
        if let Some(glow) = s.num(k).filter(|g| *g > 0.0) {
            s.set(k, 0.53125 * glow * (1.0 - old + 0.53125 * outline));
        }
    }
}

/// Bring a text source from an older file (size as a share of the height, hue, lower-case align, `anim`) up to date.
pub fn migrate(clip: &mut Clip) {
    let s = &clip.source;
    if !s.is(&["text"]) || !s.str("kind").is_empty() {
        return;
    }
    let old = Some(s.str("anim")).filter(|a| !matches!(*a, "" | "None"));
    let mut fresh = new_source(if old.is_some() { "animator" } else { "block" });
    if let Some(text) = s.0.get("text") {
        fresh.set("text", text.clone());
    }
    if !s.str("font").is_empty() {
        fresh.set("font", s.str("font"));
    }
    fresh.set("size", ((s.num("size").unwrap_or(0.16) * 720.0) / K::TEXT_PX_PER_SIZE).max(K::TEXT_SIZE_MIN));
    fresh.set("color", hue_hex(s.num("hue").unwrap_or(0.0)));
    fresh.set("align", match s.str("align") {
        "left" => 1,
        "right" => 2,
        _ => 0,
    });
    let preset = old.map(|o| match o {
        "Scroll Left" => "Scroll Left",
        "Scroll Up" => "Scroll Up",
        "Words" => "Flicker",
        "Bounce" => "Wave",
        _ => "Type On & Off",
    });
    clip.source = fresh;
    if let Some(preset) = preset {
        apply_preset(clip, preset);
    }
}

fn hue_hex(h: f64) -> String {
    let f = |n: f64| {
        let k = (n + h * 6.0) % 6.0;
        round(255.0 * (1.0 - k.min(4.0 - k).min(1.0).max(0.0))) as u8
    };
    format!("#{:02x}{:02x}{:02x}", f(5.0), f(3.0), f(1.0))
}

// ---------- presets ----------
// Rebuilt from Arena's own Text Animator presets (Documents/Resolume Arena/Presets/Sources/Text Animator/*.xml):
// the same settings, the same parameters animated over the same ranges and curves. Arena times an animation as
// 5 s (its defaultDuration) x DurationSource scale / Speed. (MECHANICS.md "Text presets")
pub const PRESETS: &[&str] = &["Type On & Off", "Flicker", "One Shot", "Wave", "Dangle", "Countdown from 10", "Countdown from 10 with fade"];

const LINEAR: &str = "linear";

fn seconds(scale: f64, speed: f64) -> f64 {
    (5.0 * scale) / speed
}

fn timed(min: f64, max: f64, duration: f64, direction: i32, play_mode: &str, points: &[(f64, f64, &str, &str)]) -> Anim {
    let mut a = Anim { mode: "timeline".into(), duration, direction, play_mode: play_mode.into(), ..Anim::new(min, max) };
    if !points.is_empty() {
        a.env = Envelope::of(points);
    }
    a
}

/// The swing of Wave and Dangle: Rotation between these (radians), eased, back and forth.
fn swing() -> Anim {
    timed(-0.35763057646456086, 0.28208202266119242, seconds(0.10181342230902772, 0.877661323645903), -1, "bounce", &[(0.0, 0.0, "inout", "sine"), (1.0, 1.0, LINEAR, LINEAR)])
}

type Preset = (Value, Vec<(&'static str, Anim)>);

fn preset(name: &str) -> Option<Preset> {
    Some(match name {
        // each character switches on at 0.5278 of a 2.75 s loop, 100 ms after the one before, and all go off at the loop's end
        "Type On & Off" => (
            json!({ "animated": true, "opacity": 0 }),
            vec![("opacity", timed(0.0, 1.0, seconds(1.0, 1.8195149941224851), 1, "loop", &[(0.0, 0.0, LINEAR, LINEAR), (0.5278, 0.0, LINEAR, LINEAR), (0.5288, 1.0, LINEAR, LINEAR), (1.0, 1.0, LINEAR, LINEAR)]))],
        ),
        // each character's opacity jumps to a random value every 0.0508 of 5 s / 0.59 (Interval), 108.6 ms apart
        "Flicker" => (
            json!({ "animated": true, "delay": 108.6484375, "opacity": 0.779 }),
            vec![("opacity", timed(0.0, 1.0, 0.050809775476619093 * seconds(1.0, 0.5904375628230234), 1, "random", &[]))],
        ),
        // the line, played once backward: Opacity 1 -> 0 in 1.18 s, Scale 3.33 -> 0 in 0.39 s, Rotation 0 -> -0.356 rad in 0.19 s
        "One Shot" => (
            json!({ "animated": true, "range": 1, "size": 1.575860031512605, "opacity": 0, "scale": 0, "rotation": -0.356 }),
            vec![
                ("opacity", timed(0.0, 1.0, seconds(1.0, 4.220968542463465), -1, "once", &[])),
                ("scale", timed(0.0, 3.330126710199005, seconds(0.3330126710199005, 4.245754919333939), -1, "once", &[])),
                ("rotation", timed(-0.35600565071288237, 0.0, seconds(0.05666005907960196, 1.5014868797502379), -1, "once", &[])),
            ],
        ),
        // characters sway around a point 219 px below them, 100 ms apart
        "Wave" => (json!({ "animated": true, "anchorY": -219.2109375 }), vec![("rotation", swing())]),
        // characters hang from a point 272 px above them and swing, 100 ms apart
        "Dangle" => (json!({ "animated": true, "anchorY": 271.978515625 }), vec![("rotation", swing())]),
        // the lines 10 ... 0 as one block; it holds 0.7 s, then slides up one line in 0.3 s, nine times over 10 s, once.
        // Arena: Animated Position Y 7950 puts the first line in the middle, Anchor Y steps one line pitch at a time
        // (0.5 -> 0.0605 of -16384..16384 in nine equal steps). Here one step is one line of our own layout.
        "Countdown from 10" => {
            let (size, lines) = (8.86012012283237, 11.0);
            let line = size * K::TEXT_PX_PER_SIZE * 1.2;
            let mut pts = vec![(0.0, 0.0, LINEAR, LINEAR)];
            for i in 0..9 {
                let i = f64::from(i);
                pts.extend([(i / 10.0 + 0.07, i / 9.0, LINEAR, LINEAR), ((i + 1.0) / 10.0, (i + 1.0) / 9.0, LINEAR, LINEAR)]);
            }
            pts.push((1.0, 1.0, LINEAR, LINEAR));
            (
                json!({ "text": "10\n9\n8\n7\n6\n5\n4\n3\n2\n1\n0", "size": size, "align": 1, "animated": true, "range": 3, "delay": 4, "aPosY": ((lines - 1.0) / 2.0) * line }),
                vec![("anchorY", timed(0.0, -9.0 * line, seconds(1.0, 0.5), 1, "once", &pts))],
            )
        }
        // one line at a time (the Text itself is animated over its lines in 10 s, once), each fading out in its second
        "Countdown from 10 with fade" => {
            let mut pts = Vec::new();
            for i in 0..10 {
                let a = f64::from(i) / 10.0;
                pts.extend([(a + if i > 0 { 0.001 } else { 0.0 }, 1.0, LINEAR, LINEAR), (a + 0.05, 1.0, "in", "quad"), (a + 0.09, 0.0, LINEAR, LINEAR), (a + 0.1, 0.0, LINEAR, LINEAR)]);
            }
            (
                json!({ "text": "10\n9\n8\n7\n6\n5\n4\n3\n2\n1", "size": 10, "align": 1, "posY": -51.759765625, "animated": true, "range": 2 }),
                vec![("line", timed(0.0, 10.0, 10.0, 1, "once", &[])), ("opacity", timed(0.0, 1.0, 10.0, 1, "once", &pts))],
            )
        }
        // only for text clips saved by earlier versions of this app (not Arena presets)
        "Scroll Left" => (json!({ "range": 3 }), vec![("aPosX", timed(1400.0, -1400.0, 8.0, 1, "loop", &[]))]),
        "Scroll Up" => (json!({ "range": 3 }), vec![("aPosY", timed(900.0, -900.0, 8.0, 1, "loop", &[]))]),
        _ => return None,
    })
}

/// Put a preset on a Text Animator clip: its settings, and animations on the source parameters.
pub fn apply_preset(clip: &mut Clip, name: &str) {
    let Some((settings, anims)) = preset(name) else { return };
    // a preset starts from Arena's defaults, then sets what the preset file sets
    let s = &mut clip.source.0;
    s.extend(object(animator_defaults()));
    s.extend(object(json!({ "opacity": 1, "posX": 0, "posY": 0 })));
    if PRESETS.contains(&name) {
        // every Arena text preset uses Arial Black, Regular
        s.extend(object(json!({ "font": "Arial Black", "style": "Regular" })));
    }
    s.extend(object(settings));
    let all = clip.anims.get_or_insert_default();
    all.retain(|k, _| !k.starts_with("source."));
    all.extend(anims.into_iter().map(|(k, a)| (format!("source.{k}"), a)));
}

