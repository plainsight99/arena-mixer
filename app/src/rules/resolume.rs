//! Import of Resolume Arena's own files: Advanced Output presets (.xml) and compositions (.avc). Read from the
//! structure of files saved by Arena 6 / 7. What has no counterpart here is left out and listed in the notes.
use super::constants as K;
use super::model::{clamp_bpm, tidy_groups, Runtime};
use super::output::{Pt, Screen, Slice, Warp};
use super::types::{Clip, Column, Comp, Deck, Defaults, Effect, Layer, Source};
use super::xml::{self, Node};
use super::{round, text};
use serde_json::json;

/// What to tell the person, each with how often it came up, in the order it was found.
#[derive(Default)]
struct Notes(Vec<(String, u32)>);

impl Notes {
    fn count(&mut self, what: impl Into<String>) {
        let what = what.into();
        match self.0.iter_mut().find(|n| n.0 == what) {
            Some(n) => n.1 += 1,
            None => self.0.push((what, 1)),
        }
    }
    fn lines(self) -> impl Iterator<Item = String> {
        self.0.into_iter().map(|(what, n)| format!("{n} × {what}"))
    }
}

fn points(n: Option<&Node>) -> Vec<Pt> {
    n.into_iter().flat_map(|n| n.kids("v")).map(|v| [v.attr_num("x").unwrap_or(0.0), v.attr_num("y").unwrap_or(0.0)]).collect()
}
fn four(p: &[Pt]) -> Option<[Pt; 4]> {
    p.try_into().ok()
}
/// A number that counts as missing when it is 0.
fn size(n: Option<&Node>, attr: &str) -> Option<f64> {
    n?.attr_num(attr).filter(|v| *v != 0.0)
}
fn is_on(n: &Node, name: &str) -> bool {
    n.text(name) == Some("1")
}
fn dist(a: Pt, b: Pt) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// 3×3 matrix (row-major) taking the four points `src` onto `dst` (both TL, TR, BR, BL).
fn homography(src: &[Pt; 4], dst: &[Pt; 4]) -> Option<[f64; 9]> {
    // solve the 8 unknowns of [a b c; d e f; g h 1] by Gaussian elimination
    let mut a = [[0.0f64; 9]; 8];
    for (i, ([x, y], [u, v])) in src.iter().zip(dst).enumerate() {
        a[2 * i] = [*x, *y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, *u];
        a[2 * i + 1] = [0.0, 0.0, 0.0, *x, *y, 1.0, -v * x, -v * y, *v];
    }
    for c in 0..8 {
        let p = (c..8).fold(c, |p, r| if a[r][c].abs() > a[p][c].abs() { r } else { p });
        if a[p][c].abs() < 1e-12 {
            return None;
        }
        a.swap(c, p);
        let pivot = a[c];
        for (_, row) in a.iter_mut().enumerate().filter(|(r, _)| *r != c) {
            let f = row[c] / pivot[c];
            for k in c..9 {
                row[k] -= f * pivot[k];
            }
        }
    }
    Some(std::array::from_fn(|i| if i == 8 { 1.0 } else { a[i][8] / a[i][i] }))
}

fn apply_h(h: &[f64; 9], [x, y]: Pt) -> Pt {
    let w = h[6] * x + h[7] * y + h[8];
    [(h[0] * x + h[1] * y + h[2]) / w, (h[3] * x + h[4] * y + h[5]) / w]
}

pub struct Screens {
    pub screens: Vec<Screen>,
    pub notes: Vec<String>,
}

/// The preset an Advanced Output file stands for, when it holds no screens of its own.
pub fn preset_named(file: &str) -> Option<String> {
    let setup = xml::parse(file).filter(|r| r.tag == "ScreenSetup" && r.kid("screens").is_none())?;
    setup.attr("presetFile").filter(|n| !n.is_empty()).map(Into::into)
}

/// An Advanced Output preset saved by Arena as screens for this app.
pub fn import_advanced_output(file: &str, comp: &Comp) -> Result<Screens, String> {
    let root = xml::parse(file);
    let setup = root.as_ref().and_then(|r| if r.tag == "ScreenSetup" { Some(r) } else { r.kid("ScreenSetup") });
    let setup = setup.ok_or("This isn't a Resolume Advanced Output preset (no ScreenSetup inside).")?;
    let mut notes = Notes::default();
    let mut said = Vec::new();
    let texture = setup.kid("CurrentCompositionTextureSize");
    let (cw, ch) = (size(texture, "width").unwrap_or(comp.width), size(texture, "height").unwrap_or(comp.height));
    // slices are stored in the pixels of the composition the preset was made with
    let scale = [comp.width / cw, comp.height / ch];
    if scale != [1.0, 1.0] {
        said.push(format!("The preset was made for a {cw} × {ch} composition; the input rectangles were scaled to this {} × {} one.", comp.width, comp.height));
    }
    let soft = |name| setup.kid("SoftEdging").and_then(|s| s.num(name));
    let soft = [soft("Power").unwrap_or(K::SOFT_POWER), soft("Luminance").unwrap_or(K::SOFT_LUMINANCE), soft("Gamma Red").unwrap_or(K::SOFT_GAMMA)];

    let mut screens = Vec::new();
    for (i, sx) in setup.kid("screens").into_iter().flat_map(|s| s.kids("Screen")).enumerate() {
        let device = sx.kid("OutputDevice").and_then(|d| d.children.first());
        let (w, h) = (size(device, "width").unwrap_or(cw), size(device, "height").unwrap_or(ch));
        let kind = device.map_or("", |d| d.tag.as_str());
        let mut s = Screen::new(i, comp, if kind == "OutputDeviceVirtual" { "Virtual" } else { "Output" });
        let out = |name| sx.param_in("Output", name).and_then(|p| p.attr_num("value"));
        if let Some(name) = [sx.text("Name"), sx.attr("name")].into_iter().flatten().find(|n| !n.is_empty()) {
            s.name = name.into();
        }
        s.enabled = sx.text("Enabled") != Some("0");
        (s.width, s.height) = (w, h);
        s.opacity = out("Opacity").unwrap_or(1.0);
        // Arena's adjustments run -1..1 around 0; ours are an offset (brightness) and gains around 1
        s.brightness = out("Brightness").unwrap_or(0.0);
        [s.contrast, s.red, s.green, s.blue] = ["Contrast", "Red", "Green", "Blue"].map(|n| 1.0 + out(n).unwrap_or(0.0));
        s.extra.insert("resolumeDisplay".into(), json!(device.and_then(|d| d.attr("name")).filter(|n| !n.is_empty())));
        s.slices.clear();
        if !matches!(kind, "" | "OutputDeviceDisplay" | "OutputDeviceVirtual") {
            notes.count(format!("screen output of type {} (kept as a window)", kind.replace("OutputDevice", "")));
        }
        for el in sx.kid("layers").into_iter().flat_map(|l| &l.children) {
            if el.tag == "Slice" {
                s.slices.push(read_slice(el, (w, h), comp, scale, soft, &mut notes));
            } else {
                notes.count(format!("{} (not imported)", el.tag));
            }
        }
        screens.push(s);
    }
    if screens.is_empty() {
        return Err("The preset has no screens.".into());
    }
    said.extend(notes.lines());
    Ok(Screens { screens, notes: said })
}

fn read_slice(el: &Node, (w, h): (f64, f64), comp: &Comp, [kx, ky]: [f64; 2], soft: [f64; 3], notes: &mut Notes) -> Slice {
    let mut sl = Slice::new(el.text("Name").filter(|n| !n.is_empty()).unwrap_or("Slice"), w, h, comp);
    sl.enabled = el.text("Enabled") != Some("0");
    if let Some(p) = four(&points(el.kid("InputRect"))) {
        let least = |k: usize| p.iter().map(|p| p[k]).fold(f64::INFINITY, f64::min);
        let most = |k: usize| p.iter().map(|p| p[k]).fold(f64::NEG_INFINITY, f64::max);
        sl.input = [least(0) * kx, least(1) * ky, (most(0) - least(0)) * kx, (most(1) - least(1)) * ky];
        // a turned input rectangle: the angle of its top edge
        let angle = ((p[1][1] - p[0][1]).atan2(p[1][0] - p[0][0]) * 180.0) / std::f64::consts::PI;
        if angle.abs() > 0.01 {
            sl.rotation = angle;
            let (wd, hd) = (dist(p[1], p[0]), dist(p[3], p[0]));
            let [cx, cy] = [0, 1].map(|k| p.iter().map(|p| p[k]).sum::<f64>() / 4.0);
            sl.input = [(cx - wd / 2.0) * kx, (cy - hd / 2.0) * ky, wd * kx, hd * ky];
        }
    }
    let out = |name| el.param_in("Output", name).and_then(|p| p.attr_num("value")).unwrap_or(0.0);
    let flip = out("Flip");
    sl.flip_h = flip == 1.0 || flip == 3.0;
    sl.flip_v = flip == 2.0 || flip == 3.0;
    sl.brightness = 1.0 + out("Brightness");
    for k in ["Contrast", "Red", "Green", "Blue"] {
        if out(k) != 0.0 {
            notes.count(format!("slice {} adjustment (not imported)", k.to_lowercase()));
        }
    }
    if el.param_in("Output", "Is Key").and_then(|p| p.attr("value")) == Some("1") {
        notes.count("slice \"Is Key\" (not imported)");
    }
    if is_on(el, "SoftEdgeEnable") {
        sl.soft.enabled = true;
        [sl.soft.power, sl.soft.luminance, sl.soft.gamma] = soft;
        notes.count("soft edge switched on, but its widths have to be set here (Arena works them out from the overlap)");
    }
    if let Some(src) = el.text("Input Source").filter(|s| !matches!(*s, "" | "0:1")) {
        notes.count(format!("slice input other than the composition ({src}); set it in the slice's Input"));
    }
    // Output: Arena first lays a warp grid over the slice's rectangle, then a four-corner (perspective) fit on top
    let warper = el.kid("Warper");
    let grid = warper.and_then(|w| w.kid("BezierWarper"));
    let verts = points(grid.and_then(|g| g.kid("vertices")));
    let count = |attr| size(grid, attr).unwrap_or(0.0) as usize;
    let (gw, gh) = (count("controlWidth"), count("controlHeight"));
    let side = |name| four(&points(warper.and_then(|w| w.at(&["Homography", name]))));
    let dst = side("dst");
    if gw > 1 && gh > 1 && verts.len() == gw * gh {
        let h = side("src").zip(dst).and_then(|(s, d)| homography(&s, &d));
        let place = |p: &Pt| h.as_ref().map_or(*p, |h| apply_h(h, *p));
        let flat = Slice { corners: [verts[0], verts[gw - 1], verts[gw * gh - 1], verts[gw * (gh - 1)]], ..Slice::default() };
        // is the grid still flat (every point where straight lines between its corners put it)?
        let straight = flat.make_warp("Linear", gw - 1, gh - 1).points;
        let bent = verts.iter().zip(straight).any(|(a, b)| dist(*a, b) >= 1.0);
        if bent {
            let mode = if warper.and_then(|w| w.text("Point Mode")) == Some("PM_BEZIER") { "Bezier" } else { "Linear" };
            sl.warp = Some(Warp { mode: mode.into(), cols: gw - 1, rows: gh - 1, points: verts.iter().map(place).collect() });
            notes.count("warped slice (grid points imported; the curve between points can differ slightly from Arena)");
        }
        sl.corners = flat.corners.each_ref().map(place);
    } else if let Some(c) = dst.or_else(|| four(&points(el.kid("OutputRect")))) {
        sl.corners = c;
    }
    sl
}

// ---------- compositions ----------
const IMAGES: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp", "heic", "tif", "tiff"];

/// "HardLight" -> "Hard Light"
fn spaced(name: &str) -> String {
    let mut out = String::new();
    let mut lower = false;
    for c in name.chars() {
        if lower && c.is_ascii_uppercase() {
            out.push(' ');
        }
        lower = c.is_ascii_lowercase();
        out.push(c);
    }
    out
}

/// Arena's mixer type names ("Add", "HardLight", "Add50", "LumaKeyI") as this app's blend names.
fn blend_name(kind: Option<&str>) -> Option<String> {
    let kind = kind?;
    let (name, fifty) = kind.strip_suffix("50").map_or((kind, ""), |n| (n, "50 "));
    let spaced = spaced(name);
    let name = match &*spaced {
        "Black And White" => "B&W",
        "Mix To Black" => "to Black",
        "Mix To White" => "to White",
        n => n,
    };
    Some(format!("{fifty}{name}")).filter(|n| K::BLENDS.contains(&&**n))
}

/// Effects whose parameters are scaled differently here: the only parameters carried over for them.
fn special(effect: &str) -> Option<fn(&str, f64) -> Option<f64>> {
    Some(match effect {
        "Colorize" => |p, v| (p == "Hue").then_some(v),
        // Arena stores Brightness and Contrast as -1..1 around 0; here Brightness is added (0 = none) and Contrast multiplies (1 = none)
        "Brightness & Contrast" => |p, v| match p {
            "Brightness" => Some(v),
            "Contrast" => Some(1.0 + v),
            _ => None,
        },
        // Arena stores Levels as 0..1 with 0.5 = no change. Base and Ratio are straight lines onto -1..1 and 0..2;
        // Midpoint runs 0..4 with 1 in the middle, taken here as 4 v^2 (estimated: it fits both ends and the middle).
        "Levels" => |p, v| match p {
            "Base" => Some(2.0 * v - 1.0),
            "Midpoint" => Some(4.0 * v * v),
            "Ratio" => Some(2.0 * v),
            _ => None,
        },
        _ => return None,
    })
}

fn effect_name(kind: &str) -> String {
    match kind {
        "BrightnessContrast" => "Brightness & Contrast".into(),
        "InvertRGB" => "Invert RGB".into(),
        "ShiftRGB" => "Shift RGB".into(),
        k => spaced(k),
    }
}

/// Where a transform lands: x, y, scale, rotation of a layer or a clip.
type TransformInto<'a> = Option<[&'a mut f64; 4]>;

/// The effects of a RenderPassChain as this app's effects; fills the transform from the Transform effect.
fn read_chain(track: Option<&Node>, mut transform: TransformInto, notes: &mut Notes, place: &str) -> Vec<Effect> {
    let mut out = Vec::new();
    let passes = track.and_then(|t| t.kid("RenderPass")).into_iter().flat_map(|c| c.kids("RenderPass"));
    for rp in passes {
        let is_effect = |n: &Node| n.attr("baseType") == Some("Effect");
        // an effect can be wrapped with its Opacity and blend mixer
        let (pass, mix, off) = if rp.attr("type") == Some("DryWetEffect") {
            let Some(inner) = rp.kids("RenderPass").find(|x| is_effect(x)) else { continue };
            let mixer = rp.at(&["ChoosableMixer", "RenderPass"]);
            let mix = mixer.and_then(|m| m.num("Opacity")).or_else(|| rp.num("Opacity")).unwrap_or(1.0);
            // the B (bypass) button of an effect is saved on this wrapper, not on the effect inside it
            (inner, mix, is_on(rp, "Bypassed"))
        } else if is_effect(rp) {
            (rp, 1.0, false)
        } else {
            continue;
        };
        let kind = pass.attr("type").unwrap_or("");
        match kind {
            "FormatConversion" => continue,
            "TransformEffect" => {
                if let Some(t) = &mut transform {
                    read_transform(pass, t);
                }
                continue;
            }
            _ => {}
        }
        let title = effect_name(kind);
        let Some((name, defs)) = [&*title, kind].into_iter().find_map(|n| Some((n, K::effect(n)?))) else {
            notes.count(format!("{place} effect \"{kind}\" (no counterpart, left out)"));
            continue;
        };
        let mut e = Effect::new(name);
        // Arena saves only the parameters that were changed. Those with the same name and meaning here are carried
        // over; the rest are counted so the person knows to check that effect.
        let mut lost = false;
        let params = pass.kid("Params").into_iter().flat_map(|ps| ps.children.iter().filter(|p| matches!(&*p.tag, "Param" | "ParamRange")));
        for p in params {
            let param = p.attr("name").unwrap_or("");
            let Some(i) = defs.iter().position(|d| d.0 == param) else {
                lost = true;
                continue;
            };
            let (_, _, min, max) = defs[i];
            let v = match special(name) {
                Some(f) => f(param, p.attr_num("value").unwrap_or(0.0)),
                None => Some(min + (max - min) * p.unit().clamp(0.0, 1.0)),
            };
            match v {
                Some(v) => e.values[i] = v.clamp(min, max),
                None => lost = true,
            }
        }
        if lost {
            notes.count(format!("{place} effect \"{title}\": settings that don't match this app's version of it (check the effect)"));
        }
        e.mix = mix;
        e.bypass = off || pass.attr("bypassed") == Some("1") || is_on(pass, "Bypassed");
        notes.count(format!("{place} effect \"{title}\" imported (its look can differ from Arena's)"));
        out.push(e);
    }
    out
}

fn read_transform(pass: &Node, [x, y, scale, rotation]: &mut [&mut f64; 4]) {
    **x = pass.num("Position X").unwrap_or(0.0);
    **y = pass.num("Position Y").unwrap_or(0.0);
    if let Some(p) = pass.param("Scale") {
        let percent = p.attr_num("default").is_some_and(|d| d > 10.0);
        **scale = p.attr_num("value").unwrap_or(100.0) / if percent { 100.0 } else { 1.0 };
    }
    if let Some(p) = pass.param("Rotation Z").or_else(|| pass.param("Rotation")) {
        // stored as a fraction of a turn when small, as degrees otherwise
        let v = p.attr_num("value").unwrap_or(0.0);
        **rotation = if v.abs() <= 1.0 { v * 360.0 } else { v };
    }
}

/// The pass inside a track's mixer ("Blend" or "Transition").
fn mixer<'a>(track: Option<&'a Node>, name: &str) -> Option<&'a Node> {
    track?.kid_named("ChoosableMixer", name)?.kid("RenderPass")
}

pub struct Composition {
    pub comp: Comp,
    pub notes: Vec<String>,
    /// How many media files the show uses.
    pub files: usize,
}

/// A composition saved by Arena (.avc) as a composition for this app.
pub fn import_composition(file: &str, d: &Defaults) -> Result<Composition, String> {
    let root = xml::parse(file).filter(|r| r.tag == "Composition").ok_or("This isn't a Resolume composition (.avc).")?;
    let root = &root;
    let mut notes = Notes::default();
    let major = size(root.kid("versionInfo"), "majorVersion").unwrap_or(7.0);
    let info = root.kid("CompositionInfo");
    let info_text = |k| info.and_then(|i| i.attr(k)).filter(|t| !t.is_empty());
    let mut comp = Comp::empty(d);
    comp.name = info_text("name").or_else(|| root.text("Name").filter(|t| !t.is_empty())).unwrap_or("Imported").into();
    comp.description = info_text("description").unwrap_or("").into();
    comp.width = size(info, "width").unwrap_or(comp.width);
    comp.height = size(info, "height").unwrap_or(comp.height);
    comp.tempo.bpm = clamp_bpm(root.kid("TempoController").and_then(|t| t.num("Tempo")).unwrap_or(K::TEMPO_DEFAULT));

    // layers (layerIndex 0 = bottom, as here)
    let ordered = |tag, index| {
        let mut v: Vec<&Node> = root.kids(tag).collect();
        v.sort_by(|a, b| a.attr_num(index).unwrap_or(0.0).total_cmp(&b.attr_num(index).unwrap_or(0.0)));
        v
    };
    let layers = ordered("Layer", "layerIndex");
    let count = |attr| root.attr_num(attr).unwrap_or(0.0) as usize;
    let n_layers = count("numLayers").max(layers.len()).max(1);
    comp.layers = (0..n_layers).map(|i| Layer::new(i, d)).collect();
    for (lay, lx) in comp.layers.iter_mut().zip(&layers) {
        read_layer(lay, lx, (comp.width, comp.height), &mut notes);
    }
    let n_columns = count("numColumns").max(1);
    let column_name = |i: usize| root.kids("Column").find(|c| c.attr_num("columnIndex") == Some(i as f64))?.text("Name").filter(|n| !n.is_empty());
    comp.columns = (0..n_columns).map(|i| Column::new(column_name(i).map_or_else(|| format!("Column {}", i + 1), Into::into))).collect();

    // decks and clips
    let mut files = 0;
    comp.decks.clear();
    for (i, dx) in ordered("Deck", "deckIndex").into_iter().enumerate() {
        let name = info.and_then(|n| n.kids("DeckInfo").nth(i)?.attr("name")).filter(|n| !n.is_empty());
        let mut deck = Deck::empty(name.map_or_else(|| format!("Deck {}", i + 1), Into::into), n_layers, n_columns);
        for cx in dx.kids("Clip") {
            let at = |attr| cx.attr_num(attr).map(|v| v as usize);
            let (Some(l), Some(c)) = (at("layerIndex"), at("columnIndex")) else { continue };
            let Some(slot) = deck.clips.get_mut(l).and_then(|row| row.get_mut(c)) else { continue };
            if let Some(clip) = read_clip(cx, major, &mut notes) {
                files += usize::from(clip.source.is(&["video", "image", "audio"])) + usize::from(clip.audio.path.is_some());
                *slot = Some(clip);
            }
        }
        comp.decks.push(deck);
    }
    if comp.decks.is_empty() {
        comp.decks.push(Deck::empty("Deck 1".into(), n_layers, n_columns));
    }
    comp.deck = count("currentDeckIndex").min(comp.decks.len() - 1);

    // composition: master, speed, effects, crossfader. The master fader always starts at 100 %: where it stood when
    // the file was saved is a moment of a show, not a setting
    let track = root.kid("VideoTrack");
    let was = track.and_then(|t| t.num("Opacity")).unwrap_or(1.0);
    if was < 1.0 {
        notes.count(format!("master fader set to 100 % (the file had it at {} %)", round(was * 100.0)));
    }
    if let Some(p) = root.param("Speed") {
        comp.speed = p.attr_num("value").unwrap_or(1.0).min(K::MASTER_SPEED_MAX);
    }
    comp.effects = read_chain(track, None, &mut notes, "composition");
    let xf = root.at(&["CrossFader", "VideoTrack", "ChoosableMixer", "RenderPass"]);
    if let Some(blend) = blend_name(xf.and_then(|p| p.attr("type"))) {
        comp.crossfader.blend = blend;
    }
    let mut rt = Runtime::new(&comp);
    tidy_groups(&mut comp, &mut rt);
    Ok(Composition { comp, notes: notes.lines().collect(), files })
}

fn read_layer(lay: &mut Layer, lx: &Node, comp: (f64, f64), notes: &mut Notes) {
    let track = lx.kid("VideoTrack");
    if let Some(name) = lx.text("Name").filter(|n| !n.is_empty()) {
        lay.name = name.into();
    }
    let blend = mixer(track, "Blend");
    if let Some(b) = blend_name(blend.and_then(|p| p.attr("type"))) {
        lay.blend = b;
    }
    // layer faders start at 100 % like the master: where they stood when the file was saved is a moment of a show
    let was = [lx.num("Master"), blend.and_then(|p| p.num("Opacity"))];
    if was.into_iter().flatten().any(|v| v < 1.0) {
        notes.count("layer faders set to 100 % (the file had them lower)");
    }
    if let Some(b) = blend_name(mixer(track, "Transition").and_then(|p| p.attr("type"))) {
        lay.transition.blend = b;
    }
    if let Some(p) = lx.kid("ClipTransition").and_then(|t| t.param("Duration")) {
        lay.transition.duration = p.attr_num("value").unwrap_or(0.0).min(K::TRANSITION_MAX);
    }
    let own = |name| track.and_then(|t| t.num(name)).unwrap_or(0.0);
    let own = (own("Width"), own("Height"));
    if own.0 != 0.0 && own.1 != 0.0 && own != comp {
        (lay.width, lay.height) = own;
    }
    let t = &mut lay.transform;
    lay.effects = read_chain(track, Some([&mut t.x, &mut t.y, &mut t.scale, &mut t.rotation]), notes, "layer");
    lay.bypass = is_on(lx, "Bypassed");
    lay.solo = is_on(lx, "Solo");
}

/// A Text Animator (TextGenerator) or Text Block (BlockTextGenerator) source with its settings.
fn read_text(rp: &Node, major: f64) -> Source {
    let animator = rp.attr("type") == Some("TextGenerator");
    let mut s = text::new_source(if animator { "animator" } else { "block" });
    for (key, name) in [("text", "Text"), ("font", "Font"), ("style", "Style")] {
        if let Some(t) = rp.text(name) {
            s.set(key, t.replace('\r', ""));
        }
    }
    s.set("text", s.str("text").trim().to_string());
    // colours are stored as one number with red in the lowest byte (0xAABBGGRR), as Example.avc shows
    for (key, name) in [("color", "Color"), ("outlineColor", "Outline Color")] {
        if let Some(n) = rp.num(name) {
            let n = n as i64;
            s.set(key, format!("#{:02x}{:02x}{:02x}", n & 255, (n >> 8) & 255, (n >> 16) & 255));
        }
    }
    let mut numbers = vec![
        ("size", "Size"), ("align", "Alignment"), ("valign", "AlignmentVertically"), ("posX", "Position X"), ("posY", "Position Y"), ("spacingX", "Spacing X"),
        ("spacingY", "Spacing Y"), ("outlineWidth", "Outline Width"), ("glowIn", "Glow In"), ("glowOut", "Glow Out"), ("opacity", "Opacity"),
    ];
    if animator {
        numbers.extend([
            ("range", "Range"), ("order", "Order"), ("delay", "Delay"), ("scale", "Scale"), ("aPosX", "Animated Position X"), ("aPosY", "Animated Position Y"),
            ("rotation", "Rotation"), ("anchorX", "Anchor X"), ("anchorY", "Anchor Y"),
        ]);
        s.set("animated", rp.num("Animated").unwrap_or(0.0) > 0.0);
    }
    for (key, name) in numbers {
        if let Some(v) = rp.num(name) {
            s.set(key, v);
        }
    }
    if major < 7.0 {
        text::upgrade_old_settings(&mut s);
    }
    s
}

fn read_clip(cx: &Node, major: f64, notes: &mut Notes) -> Option<Clip> {
    let track = cx.kid("VideoTrack");
    let vs = track.and_then(|t| t.at(&["PrimarySource", "VideoSource"]));
    let preload = |tag| cx.at(&["PreloadData", tag]).and_then(|n| n.attr("value"));
    let file = vs.and_then(|v| v.kid("VideoFormatReaderSource")?.attr("fileName")).or_else(|| preload("VideoFile")).filter(|f| !f.is_empty());
    let audio = cx.at(&["AudioTrack", "PrimarySource", "AudioFileSource"]).and_then(|n| n.attr("fileName")).or_else(|| preload("AudioFile")).filter(|f| !f.is_empty());
    let kind = vs.map(|v| v.attr("type").unwrap_or(""));
    let source = match (file, kind) {
        (Some(file), _) => {
            let image = file.rsplit_once('.').is_some_and(|(_, ext)| IMAGES.contains(&&*ext.to_lowercase()));
            Source::new(json!({ "type": if image { "image" } else { "video" }, "path": file, "check": true }))
        }
        (None, Some("GeneratorVideoSource")) => {
            let vs = vs?;
            let words = vs.kids("RenderPass").find(|r| r.attr("type").is_some_and(|t| t.ends_with("TextGenerator"))).or_else(|| vs.param("Text").map(|_| vs));
            match words {
                Some(rp) => {
                    notes.count("text source imported (its parameter animations are not brought over)");
                    read_text(rp, major)
                }
                None => {
                    notes.count("generator without a counterpart (replaced by a Solid Color placeholder)");
                    Source::generator("Solid Color", 0.0)
                }
            }
        }
        (None, Some(kind)) if kind != "VideoFormatReaderSource" => {
            notes.count(format!("{} source (not available here, slot left empty)", kind.replace("VideoSource", "")));
            return None;
        }
        _ => Source::new(json!({ "type": "audio", "path": audio? })),
    };
    let mut clip = Clip::new(source, cx.text("Name"));
    if !clip.source.is(&["audio"]) {
        clip.audio.path = audio.map(Into::into);
    }
    if let Some(t) = cx.kid("Transport") {
        read_transport(&mut clip, t, cx);
    }
    // video properties
    let v = &mut clip.video;
    for (channel, name) in [(&mut v.r, "RScale"), (&mut v.g, "GScale"), (&mut v.b, "BScale"), (&mut v.a, "AScale")] {
        *channel = track.and_then(|t| t.num(name)) != Some(0.0);
    }
    if let Some(m) = mixer(track, "Blend") {
        if let Some(b) = blend_name(m.attr("type")) {
            v.blend = b;
        }
        clip.transform.opacity = m.num("Opacity").unwrap_or(1.0);
    }
    let t = &mut clip.transform;
    clip.effects = read_chain(track, Some([&mut t.x, &mut t.y, &mut t.scale, &mut t.rotation]), notes, "clip");
    // Arena draws a clip at its own pixel size (its Width and Height), centred, then applies the transform
    let own = |name| track.and_then(|t| t.num(name)).filter(|v| *v > 0.0);
    if let (Some(w), Some(h), true) = (own("Width"), own("Height"), clip.source.is(&["video", "image"])) {
        (clip.video.width, clip.video.height) = (w, h);
    }
    let default_autopilot = |s: &str| s.split_once(',').is_some_and(|(a, b)| [a, b].iter().all(|s| s.starts_with('A') && s.trim_start_matches('A').trim_start_matches('=').is_empty()));
    if cx.text("AutoPilot").is_some_and(|a| !a.is_empty() && !default_autopilot(a)) {
        notes.count("clip Auto Pilot setting (stored in a form this importer does not read; left at Layer Determined)");
    }
    Some(clip)
}

/// Position range in milliseconds, in and out points, speed, direction, play modes.
fn read_transport(clip: &mut Clip, tp: &Node, cx: &Node) {
    let range = |name| {
        let r = tp.param("Position")?.kid_named("ValueRange", name)?;
        Some((r.attr_num("min").unwrap_or(0.0), r.attr_num("max")?))
    };
    if let Some((start, end)) = range("minMax").filter(|(a, b)| b > a) {
        let len = end - start;
        if !clip.source.is(&["video", "audio"]) {
            clip.duration = len / 1000.0;
        }
        if let Some((from, to)) = range("startStop") {
            clip.in_point = ((from - start) / len).clamp(0.0, 0.99);
            clip.out_point = ((to - start) / len).min(1.0).max(clip.in_point + 0.01);
        }
    }
    let Some(tl) = tp.find("PhaseSourceTimeline").or_else(|| tp.find("PhaseSourceBPM")) else { return };
    clip.speed = tl.num("Speed").unwrap_or(1.0).clamp(0.0, K::CLIP_SPEED_MAX);
    clip.beats = round(tl.num("Beats").unwrap_or(8.0)).max(1.0);
    if tl.num("Syncmode") == Some(1.0) || cx.num("TransportType") == Some(1.0) {
        clip.transport = "BPM Sync".into();
    }
    clip.direction = match tl.num("PlayDirection") {
        Some(0.0) => -1,
        Some(2.0) => 0,
        _ => 1,
    };
    let choice = |name, of: &[&str]| of[tl.num(name).filter(|v| *v >= 0.0 && *v < of.len() as f64).unwrap_or(0.0) as usize].to_string();
    clip.play_mode = choice("PlayMode", K::PLAY_MODES);
    clip.play_mode_away = choice("PlayModeAway", K::PLAY_MODES_AWAY);
}

#[cfg(test)]
#[path = "resolume_tests.rs"]
mod tests;
