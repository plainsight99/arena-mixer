//! What a frame consists of: from the show and its running state to the list of drawing steps the engine carries out
//! (engine/core.rs). Clips -> effects -> transitions -> blends -> composition -> output screens.
use crate::engine::core::{FrameMsg, MeshRef, Op, TexRef};
use crate::engine::shaders::Shader;
use crate::rules::constants as K;
use crate::rules::model::{clip_at, group_members, group_of, layer_visible, play_clip, xf_gains, Leaving, Playing, Runtime};
use crate::rules::output::{inverse_square_to_quad, Pt, Screen, Slice};
use crate::rules::types::{Clip, ClipTransform, Comp, Effect, Group, Transform, Video};
use crate::rules::{round, shortcuts::Selection};
use std::collections::HashMap;

/// Uniform blocks start at multiples of this.
const ALIGN: usize = 256;

/// A picture that doesn't come from a drawing step: a video frame, a still, drawn text.
pub struct Picture {
    /// Its name in the engine.
    pub id: String,
    pub w: f64,
    pub h: f64,
    /// Its colour is already multiplied by its transparency.
    pub premultiplied: bool,
}

/// The moment of a clip that is wanted.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    /// Place in the clip, 0..1.
    pub pos: f64,
    /// Seconds played.
    pub t: f64,
}

impl From<&Playing> for Moment {
    fn from(p: &Playing) -> Self {
        Moment { pos: p.pos, t: p.t }
    }
}

/// Where pictures come from.
pub trait Pictures {
    /// The picture of a video, still, text, sequence or camera clip; none while it isn't there.
    fn clip(&mut self, clip: &Clip, at: Moment, beat: f64) -> Option<Picture>;
    /// The words of a Text Block effect on a picture of this size; the effect's values are size, x, y and opacity.
    fn words(&mut self, effect: &Effect, values: [f64; 4], w: u32, h: u32) -> Option<String>;
}

/// A picture buffer on the graphics card. The name says which one: drawing into it again replaces it.
#[derive(Clone, Debug, PartialEq)]
pub struct Buf {
    pub name: String,
    pub w: u32,
    pub h: u32,
}

fn buf(name: impl Into<String>, w: u32, h: u32) -> Buf {
    Buf { name: name.into(), w, h }
}

impl Buf {
    fn like(&self, name: impl Into<String>) -> Buf {
        buf(name, self.w, self.h)
    }
    fn tex(&self) -> TexRef {
        TexRef { f: Some(self.name.clone()), m: None }
    }
    fn size(&self) -> [f64; 2] {
        [f64::from(self.w), f64::from(self.h)]
    }
}

/// A value for a shader.
enum V<'a> {
    F(f64),
    I(i32),
    B(bool),
    /// 2 to 4 numbers.
    Fs(&'a [f64]),
    /// A 3×3 matrix, column by column.
    M(&'a [f64; 9]),
    /// A polygon: up to 16 points.
    Points(&'a [Pt]),
}

/// How a picture is laid into a buffer.
#[derive(Clone, Copy, Default)]
struct Place<'a> {
    x: f64,
    y: f64,
    scale: f64,
    rotation: f64,
    opacity: f64,
    /// Anchor point.
    anchor: [f64; 2],
    fit: &'a str,
    premultiplied: bool,
    video: Option<&'a Video>,
    /// The layer's own size, when it has one.
    size: Option<[f64; 2]>,
}

fn anchor(extra: &serde_json::Map<String, serde_json::Value>) -> [f64; 2] {
    ["ax", "ay"].map(|k| extra.get(k).and_then(serde_json::Value::as_f64).unwrap_or(0.0))
}

impl<'a> Place<'a> {
    fn clip(t: &'a ClipTransform, fit: &'a str, video: &'a Video, size: Option<[f64; 2]>) -> Self {
        Place { x: t.x, y: t.y, scale: t.scale, rotation: t.rotation, opacity: t.opacity, anchor: anchor(&t.extra), fit, premultiplied: false, video: Some(video), size }
    }
    /// A layer's or group's whole picture.
    fn whole(t: &Transform) -> Self {
        Place { x: t.x, y: t.y, scale: t.scale, rotation: t.rotation, opacity: 1.0, anchor: anchor(&t.extra), fit: "Stretch", premultiplied: true, video: None, size: None }
    }
}

fn moves(t: &Transform) -> bool {
    t.x != 0.0 || t.y != 0.0 || t.scale != 1.0 || t.rotation != 0.0
}

/// One entry of a stack, bottom to top.
#[derive(Clone, Copy)]
enum Item {
    Layer { layer: usize, gain: f64 },
    Group { group: usize, opacity: f64 },
    /// Everything on the crossfader's two buses, as one picture.
    Crossfader,
}

/// How the clip of a layer is drawn: the layer's Auto Size and its own size.
#[derive(Clone, Copy, Default)]
struct LayerSize<'a> {
    fit: Option<&'a str>,
    size: Option<[f64; 2]>,
}

/// What the Advanced Output editor looks at.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub screen: usize,
    pub slice: Option<usize>,
    /// The input of the slice, not the finished screen.
    pub input: bool,
}

pub const LIGHTS: (u32, u32) = (160, 90);

pub struct Composer<'a> {
    pub comp: &'a Comp,
    pub rt: &'a Runtime,
    /// The output screens (for Slice Transform and for slices that show another screen).
    pub screens: &'a [Screen],
    shaders: &'a HashMap<String, Shader>,
    pictures: &'a mut dyn Pictures,
    msg: FrameMsg,
    blob: Vec<u8>,
    /// Vertices of warped slices; they go behind the uniform blocks.
    meshes: Vec<(usize, Vec<[f32; 4]>)>,
    routing: usize,
}

impl<'a> Composer<'a> {
    pub fn new(comp: &'a Comp, rt: &'a Runtime, screens: &'a [Screen], shaders: &'a HashMap<String, Shader>, pictures: &'a mut dyn Pictures) -> Self {
        Composer { comp, rt, screens, shaders, pictures, msg: FrameMsg::default(), blob: Vec::new(), meshes: Vec::new(), routing: 0 }
    }

    /// The finished list and the bytes it refers to.
    pub fn finish(mut self) -> (FrameMsg, Vec<u8>) {
        self.msg.ulen = self.blob.len();
        self.msg.deep = self.comp.bit_depth == 16;
        for (op, vertices) in self.meshes {
            self.msg.ops[op].mesh = Some(MeshRef { at: self.blob.len(), n: vertices.len() as u32 });
            self.blob.extend_from_slice(bytemuck::cast_slice(&vertices));
        }
        (self.msg, self.blob)
    }

    /// Show a buffer in an output window.
    pub fn show(&mut self, window: &str, b: &Buf) {
        self.msg.ops.push(Op { out: Some(window.into()), f: Some(b.name.clone()), ..Op::default() });
    }

    // ---------- single steps ----------
    /// Run a shader over the whole target. Values the shader doesn't have are left out.
    fn pass(&mut self, key: &str, target: &Buf, values: &[(&str, V)], textures: &[(&str, TexRef)]) {
        let Some(sh) = self.shaders.get(key) else { return };
        let at = self.blob.len();
        self.blob.resize(at + (sh.size as usize).div_ceil(ALIGN) * ALIGN, 0);
        let block = &mut self.blob[at..];
        for (name, v) in values {
            let Some(u) = sh.uniforms.get(*name) else { continue };
            let mut put = |i: usize, v: f64| block[u.offset as usize + i * 4..][..4].copy_from_slice(&(v as f32).to_le_bytes());
            match v {
                V::F(x) => put(0, *x),
                V::Fs(xs) => xs.iter().enumerate().for_each(|(i, x)| put(i, *x)),
                // three columns, each taking the room of four numbers
                V::M(m) => m.iter().enumerate().for_each(|(i, x)| put(i / 3 * 4 + i % 3, *x)),
                V::Points(ps) => ps.iter().take(16).enumerate().for_each(|(i, p)| (0..2).for_each(|k| put(i * 4 + k, p[k]))),
                V::I(x) => block[u.offset as usize..][..4].copy_from_slice(&x.to_le_bytes()),
                V::B(x) => block[u.offset as usize..][..4].copy_from_slice(&i32::from(*x).to_le_bytes()),
            }
        }
        let x = sh.textures.iter().map(|n| textures.iter().find(|t| t.0 == n).map(|t| TexRef { f: t.1.f.clone(), m: t.1.m.clone() })).collect();
        self.msg.ops.push(Op { k: Some(key.into()), t: Some(target.name.clone()), w: target.w, h: target.h, u: at as u64, x, ..Op::default() });
    }

    fn clear(&mut self, b: &Buf, color: [f64; 4]) {
        self.pass("clear", b, &[("uColor", V::Fs(&color))], &[]);
    }

    fn copy_as(&mut self, src: &Buf, orig: &Buf, to: &Buf, gain: f64, mix: f64) {
        self.pass("copy", to, &[("uGain", V::F(gain)), ("uMix", V::F(mix)), ("uChecker", V::B(false))], &[("uTex", src.tex()), ("uOrig", orig.tex())]);
    }

    fn copy(&mut self, src: &Buf, to: &Buf) {
        self.copy_as(src, src, to, 1.0, 1.0);
    }

    /// Blend B over A. A clip transition blends a little differently.
    fn mix(&mut self, blend: &str, to: &Buf, a: &Buf, b: &Buf, o: f64, transition: bool) {
        let name = if K::BLENDS.contains(&blend) { blend } else { "Alpha" };
        let time = self.rt.clock;
        self.pass(&format!("mix:{name}"), to, &[("uO", V::F(o)), ("uTransition", V::I(transition.into())), ("uRes", V::Fs(&to.size())), ("uTime", V::F(time))], &[("uA", a.tex()), ("uB", b.tex())]);
    }

    /// Lay a picture of tw × th into a buffer.
    fn place(&mut self, tex: Option<TexRef>, tw: f64, th: f64, to: &Buf, p: Place) {
        let comp = [self.comp.width, self.comp.height];
        let [w, h] = to.size();
        let (kx, ky) = (w / comp[0], h / comp[1]);
        let on = |f: fn(&Video) -> bool| if p.video.is_none_or(f) { 1.0 } else { 0.0 };
        let own = p.video.map_or([0.0; 2], |v| [if v.height > 0.0 { v.width.max(0.0) } else { 0.0 }, v.height.max(0.0)]);
        let fit = K::FIT_MODES.iter().position(|f| *f == p.fit).unwrap_or(0);
        self.pass(
            "source",
            to,
            &[
                ("uRes", V::Fs(&[w, h])),
                ("uTexSize", V::Fs(&[tw.max(1.0), th.max(1.0)])),
                ("uFit", V::I(fit as i32)),
                ("uPos", V::Fs(&[p.x * kx, -p.y * ky])),
                ("uScaleT", V::F(p.scale)),
                ("uRot", V::F(p.rotation * std::f64::consts::PI / 180.0)),
                ("uAlpha", V::F(p.opacity)),
                ("uPremul", V::B(p.premultiplied)),
                ("uChan", V::Fs(&[on(|v| v.r), on(|v| v.g), on(|v| v.b), on(|v| v.a)])),
                ("uCustom", V::Fs(&own)),
                ("uCompSize", V::Fs(&comp)),
                ("uBox", V::Fs(&p.size.unwrap_or([0.0; 2]))),
                ("uAnchor", V::Fs(&[p.anchor[0] * kx, -p.anchor[1] * ky])),
            ],
            &tex.map(|t| ("uTex", t)).into_iter().collect::<Vec<_>>(),
        );
    }

    // ---------- clips ----------
    /// A clip with its transform and effects into `out`; `a` and `b` are free buffers of the same size.
    fn clip(&mut self, clip: &Clip, at: Moment, beat: f64, out: &Buf, [a, b]: [&Buf; 2], layer: LayerSize, effects: bool) {
        let (s, t, v) = (&clip.source, &clip.transform, &clip.video);
        let plain = t.x == 0.0 && t.y == 0.0 && t.scale == 1.0 && t.rotation == 0.0 && t.opacity == 1.0 && v.r && v.g && v.b && layer.size.is_none();
        // a generated picture fills the composition, and only its colours can be switched off
        let colours = Video { a: true, width: 0.0, height: 0.0, ..v.clone() };
        let whole = Place { premultiplied: true, ..Place::clip(t, "Stretch", &colours, layer.size) };
        let mut cur = a;
        match s.str("type") {
            // sound has no picture; an effect clip acts on the layers below (see `stack`)
            "audio" | "effect" => return self.clear(out, [0.0; 4]),
            "router" => {
                // the picture of another layer or group, as a clip (manual: Sources > Routing)
                let layer = self.comp.layers.iter().position(|l| l.id == s.str("layer"));
                let group = self.comp.groups.iter().position(|g| g.id == s.str("group"));
                if self.routing >= 2 || (layer.is_none() && group.is_none()) {
                    self.clear(a, [0.0; 4]);
                } else {
                    self.routing += 1;
                    let r = out.like(format!("router{}", self.routing));
                    match (group, layer) {
                        (Some(g), _) => {
                            let from = self.group(g, out.w, out.h, beat);
                            self.copy(&from, &r);
                        }
                        (_, Some(l)) => self.layer(l, beat, &r, &format!("R{}", self.routing)),
                        _ => {}
                    }
                    self.routing -= 1;
                    let [w, h] = r.size();
                    self.place(Some(r.tex()), w, h, a, whole);
                }
            }
            "gen" => {
                let target = if plain && clip.effects.is_empty() { out } else { a };
                let num = |key, or| s.num(key).unwrap_or(or);
                self.pass(&format!("gen:{}", s.str("gen")), target, &[("uTime", V::F(at.t)), ("uBeat", V::F(beat)), ("uRes", V::Fs(&out.size())), ("uHue", V::F(num("hue", 0.0))), ("uScale", V::F(num("scale", 1.0)))], &[]);
                cur = target;
                if !plain {
                    let [w, h] = a.size();
                    self.place(Some(a.tex()), w, h, b, whole);
                    cur = b;
                }
            }
            _ => {
                let p = self.pictures.clip(clip, at, beat);
                let premultiplied = v.alpha_type == "Premultiplied" || p.as_ref().is_some_and(|p| p.premultiplied);
                let (tw, th) = p.as_ref().map_or((1.0, 1.0), |p| (p.w, p.h));
                let fit = layer.fit.unwrap_or(if t.fit.is_empty() { "Original" } else { &t.fit });
                self.place(p.map(|p| TexRef { m: Some(p.id), f: None }), tw, th, a, Place { premultiplied, ..Place::clip(t, fit, v, layer.size) });
            }
        }
        let cur = if effects { self.effects(&clip.effects, cur, [a, b], beat, at.t) } else { cur.clone() };
        if cur != *out {
            self.copy(&cur, out);
        }
    }

    /// An effect chain, going back and forth between `a` and `b`. Gives the buffer with the result.
    fn effects<'e>(&mut self, list: impl IntoIterator<Item = &'e Effect>, from: &Buf, [a, b]: [&Buf; 2], beat: f64, time: f64) -> Buf {
        let mut cur = from.clone();
        for e in list {
            let Some(params) = K::effect(&e.kind).filter(|_| !e.bypass) else { continue };
            let to = if cur == *a { b } else { a };
            let mut p: [f64; 4] = std::array::from_fn(|i| if i < params.len() { e.value(i) } else { 0.0 });
            let mut tex = vec![("uTex", cur.tex())];
            match &*e.kind {
                "Slice Transform" => p = self.slice_rect(p[0]),
                "Text Block" => tex.extend(self.pictures.words(e, p, to.w, to.h).map(|m| ("uText", TexRef { m: Some(m), f: None }))),
                _ => {}
            }
            // Trails keeps its own last frame (one per effect and size)
            let trail = (e.kind == "Trails").then(|| to.like(format!("trail:{}:{}", e.id, to.w)));
            tex.extend(trail.as_ref().map(|t| ("uPrev", t.tex())));
            self.pass(&format!("fx:{}", e.kind), to, &[("uP", V::Fs(&p)), ("uRes", V::Fs(&to.size())), ("uBeat", V::F(beat)), ("uTime", V::F(time))], &tex);
            if let Some(t) = &trail {
                self.copy(to, t);
            }
            let blend = (!matches!(&*e.blend, "" | "Alpha")).then_some(&*e.blend);
            if e.mix < 1.0 || blend.is_some() {
                // Opacity mixes the effect in; a blend mode decides how it lies over the picture before it
                let mixed = to.like("fxmix");
                match blend {
                    Some(blend) => self.mix(blend, &mixed, &cur, to, e.mix, false),
                    None => self.copy_as(to, &cur, &mixed, 1.0, e.mix),
                }
                self.copy(&mixed, to);
            }
            cur = to.clone();
        }
        cur
    }

    /// Slice Transform: the input rectangle of a slice of screen 1, as fractions of the composition.
    fn slice_rect(&self, v: f64) -> [f64; 4] {
        let slices = self.screens.first().map_or(&[][..], |s| &s.slices);
        let i = round(v * slices.len().saturating_sub(1) as f64) as usize;
        slices.get(i).map_or([0.0, 0.0, 1.0, 1.0], |s| std::array::from_fn(|k| s.input[k] / if k % 2 == 0 { self.comp.width } else { self.comp.height }))
    }

    // ---------- layers ----------
    /// A layer's own picture (clip, transition, effects, transform) into `out`.
    fn layer(&mut self, li: usize, beat: f64, out: &Buf, prefix: &str) {
        let comp = self.comp;
        let lay = &comp.layers[li];
        let (a, b) = (out.like(format!("{prefix}a")), out.like(format!("{prefix}b")));
        let [w, h] = out.size();
        let size = LayerSize {
            fit: (!matches!(&*lay.auto_size, "" | "Off")).then_some(&*lay.auto_size),
            size: (lay.width > 0.0 && lay.height > 0.0).then(|| [lay.width * w / comp.width, lay.height * h / comp.height]),
        };
        let state = self.rt.layers.get(li);
        let playing = state.and_then(|s| s.playing.as_ref()).and_then(|p| Some((play_clip(comp, p)?, p)));
        let leaving = state.and_then(|s| s.leaving.as_ref()).and_then(|l| Some((play_clip(comp, &l.play)?, l)));
        let new = out.like(format!("{prefix}new"));
        match playing {
            Some((clip, p)) => self.clip(clip, p.into(), beat, &new, [&a, &b], size, true),
            None => self.clear(&new, [0.0; 4]),
        }
        let mut cur = new.clone();
        if let Some((clip, Leaving { play, progress, blend })) = leaving {
            let (old, mixed) = (out.like(format!("{prefix}old")), out.like(format!("{prefix}mix")));
            self.clip(clip, play.into(), beat, &old, [&a, &b], size, true);
            self.mix(blend.as_deref().unwrap_or(&lay.transition.blend), &mixed, &old, &new, progress.min(1.0), true);
            cur = mixed;
        }
        cur = self.effects(&lay.effects, &cur, [&a, &b], beat, self.rt.clock);
        if moves(&lay.transform) {
            let to = if cur == a { &b } else { &a };
            self.place(Some(cur.tex()), w, h, to, Place::whole(&lay.transform));
            cur = to.clone();
        }
        if cur != *out {
            self.copy(&cur, out);
        }
    }

    /// Blend a stack, bottom to top, onto transparent black. Gives the buffer with the result.
    fn stack(&mut self, items: &[Item], w: u32, h: u32, beat: f64, key: &str) -> Buf {
        let comp = self.comp;
        let (mut acc, mut other) = (buf(format!("{key}A"), w, h), buf(format!("{key}B"), w, h));
        self.clear(&acc, [0.0; 4]);
        for (i, item) in items.iter().enumerate() {
            let (src, blend, gain) = match *item {
                Item::Group { group, opacity } if opacity > 0.0 => (self.group(group, w, h, beat), &*comp.groups[group].blend, opacity),
                Item::Group { .. } => continue,
                Item::Crossfader => (self.crossfader(w, h, beat), "Alpha", 1.0),
                Item::Layer { layer, gain } => {
                    let lay = &comp.layers[layer];
                    if lay.mask == "One Below" {
                        continue; // drawn as the matte of the layer below
                    }
                    let clip = self.rt.layers[layer].playing.as_ref().and_then(|p| play_clip(comp, p));
                    // an effect clip: its own and its layer's effects act on everything below, mixed in by the layer fader
                    if let Some(clip) = clip.filter(|c| c.source.is(&["effect"])) {
                        let list: Vec<&Effect> = clip.effects.iter().chain(&lay.effects).filter(|e| !e.bypass).collect();
                        if gain <= 0.0 || list.is_empty() {
                            continue;
                        }
                        let orig = acc.like(format!("{key}O"));
                        self.copy(&acc, &orig);
                        let res = self.effects(list, &acc, [&acc, &other], beat, self.rt.clock);
                        let to = if res == acc { &other } else { &acc };
                        self.copy_as(&res, &orig, to, 1.0, gain.min(1.0));
                        if *to != acc {
                            std::mem::swap(&mut acc, &mut other);
                        }
                        continue;
                    }
                    let out = buf("layer", w, h);
                    self.layer(layer, beat, &out, "L");
                    if gain <= 0.0 {
                        continue;
                    }
                    let own = clip.map(|c| &*c.video.blend).filter(|b| !matches!(*b, "" | "Layer Determined"));
                    match items.get(i + 1) {
                        // the layer's brightness keeps or hides everything below (manual: same as Mask50)
                        _ if lay.mask == "All Below" => (out, "50 Mask", gain),
                        Some(Item::Layer { layer: above, gain: matte }) if comp.layers[*above].mask == "One Below" => {
                            // the layer above is a matte for just this one
                            let (m, matted) = (buf("maskSrc", w, h), buf("matted", w, h));
                            self.layer(*above, beat, &m, "M");
                            self.mix("50 Mask", &matted, &out, &m, *matte, false);
                            (matted, own.unwrap_or(&lay.blend), gain)
                        }
                        // a clip can bring its own blend mode, which wins while it plays
                        _ => (out, own.unwrap_or(&lay.blend), gain),
                    }
                }
            };
            self.mix(blend, &other, &acc, &src, gain, false);
            std::mem::swap(&mut acc, &mut other);
        }
        acc
    }

    /// The visible layers and whole groups of the composition, each with the bus it is on.
    fn items(&self) -> Vec<(Item, Option<&'a str>)> {
        let comp = self.comp;
        let mut items = Vec::new();
        let mut seen: Vec<&str> = Vec::new();
        for (layer, lay) in comp.layers.iter().enumerate() {
            let Some(g) = group_of(comp, layer) else {
                if layer_visible(comp, self.rt, layer) {
                    items.push((Item::Layer { layer, gain: lay.opacity * lay.master }, lay.bus.as_deref()));
                }
                continue;
            };
            if seen.contains(&&*g.id) {
                continue;
            }
            seen.push(&g.id);
            if self.members(g).next().is_some() {
                let group = comp.groups.iter().position(|x| x.id == g.id).unwrap_or(0);
                items.push((Item::Group { group, opacity: g.opacity * g.master }, g.bus.as_deref()));
            }
        }
        items.iter_mut().for_each(|i| i.1 = i.1.filter(|b| !b.is_empty()));
        items
    }

    fn members(&self, g: &Group) -> impl Iterator<Item = Item> + 'a {
        let (comp, rt) = (self.comp, self.rt);
        group_members(comp, &g.id).into_iter().filter(move |i| layer_visible(comp, rt, *i)).map(move |layer| Item::Layer { layer, gain: comp.layers[layer].opacity * comp.layers[layer].master })
    }

    /// The two sides of the crossfader, mixed by where it stands.
    fn crossfader(&mut self, w: u32, h: u32, beat: f64) -> Buf {
        let items = self.items();
        let mut side = |bus: &str| {
            let on: Vec<Item> = items.iter().filter(|i| i.1 == Some(bus)).map(|i| i.0).collect();
            self.stack(&on, w, h, beat, &format!("bus{bus}"))
        };
        let (a, b) = (side("A"), side("B"));
        let xf = &self.comp.crossfader;
        let out = buf("xf", w, h);
        let blend = if xf.blend.is_empty() { K::DEFAULT_XF_BLEND } else { &xf.blend };
        self.mix(blend, &out, &a, &b, xf_gains(&xf.curve, xf.phase)[1], true);
        out
    }

    /// A group as one flat picture: its layers blended on transparent black, then its effects and transform.
    fn group(&mut self, gi: usize, w: u32, h: u32, beat: f64) -> Buf {
        let g = &self.comp.groups[gi];
        let key = format!("grp{gi}");
        let members: Vec<Item> = self.members(g).collect();
        let acc = self.stack(&members, w, h, beat, &key);
        let other = self.other(&acc, &key);
        let cur = self.effects(&g.effects, &acc, [&acc, &other], beat, self.rt.clock);
        if !moves(&g.transform) {
            return cur;
        }
        let to = acc.like(format!("{key}T"));
        self.place(Some(cur.tex()), w.into(), h.into(), &to, Place::whole(&g.transform));
        to
    }

    /// The second buffer of a stack.
    fn other(&self, acc: &Buf, key: &str) -> Buf {
        let first = format!("{key}A");
        acc.like(if acc.name == first { format!("{key}B") } else { first })
    }

    /// The whole composition, w × h.
    pub fn composition(&mut self, w: u32, h: u32) -> Buf {
        let (comp, beat) = (self.comp, self.rt.beat);
        let acc = if comp.bypass {
            let acc = buf("mainA", w, h);
            self.clear(&acc, [0.0; 4]);
            acc
        } else {
            // "It renders all the layers assigned to buses first. This result is then pulled down to the first layer
            // present in the crossfader and rendered down as a single layer" (manual: Composition > Crossfader)
            let mut crossfader = Some(Item::Crossfader);
            let items: Vec<Item> = self.items().into_iter().filter_map(|(item, bus)| if bus.is_some() { crossfader.take() } else { Some(item) }).collect();
            self.stack(&items, w, h, beat, "main")
        };
        let other = self.other(&acc, "main");
        let cur = self.effects(&comp.effects, &acc, [&acc, &other], beat, self.rt.clock);
        let out = buf("comp", w, h);
        self.copy_as(&cur, &cur, &out, if comp.bypass { 0.0 } else { comp.master }, 1.0);
        out
    }

    /// What the Preview Monitor shows. `at`: the moment of a clip that isn't playing.
    pub fn preview(&mut self, what: &Selection, at: Moment, comp_buf: &Buf) -> Buf {
        let (comp, beat) = (self.comp, self.rt.beat);
        let out = comp_buf.like("preview");
        match what {
            Selection::Clip(l, c) => {
                let Some(clip) = clip_at(comp, comp.deck, *l, *c) else {
                    self.clear(&out, [0.0; 4]);
                    return out;
                };
                let live = self.rt.layers.iter().filter_map(|s| s.playing.as_ref()).find(|p| (p.deck, p.row, p.col) == (comp.deck, *l, *c));
                // A file is shown whole, as large as the monitor allows: its place and size in the composition (a
                // 1920 x 1080 clip is a quarter of a 3840 x 2160 one) belong to the output, not to checking the clip
                let mut whole = clip.clone();
                if clip.source.is(&["video", "image", "sequence", "camera"]) {
                    let t = &mut whole.transform;
                    (t.x, t.y, t.scale, t.rotation, t.fit) = (0.0, 0.0, 1.0, 0.0, "Fit".into());
                    (whole.video.width, whole.video.height) = (0.0, 0.0);
                }
                self.clip(&whole, live.map_or(at, Into::into), beat, &out, [&out.like("pa"), &out.like("pb")], LayerSize::default(), true);
            }
            Selection::Group(id) => {
                let from = match comp.groups.iter().position(|g| g.id == *id) {
                    Some(g) => self.group(g, out.w, out.h, beat),
                    None => comp_buf.clone(),
                };
                self.copy(&from, &out);
            }
            Selection::Layer(l) if *l < comp.layers.len() => self.layer(*l, beat, &out, "P"),
            _ => self.copy(comp_buf, &out),
        }
        out
    }

    /// The small picture of a clip in the grid; `playing`: where it is, when it plays.
    pub fn thumbnail(&mut self, clip: &Clip, name: String, playing: Option<Moment>, w: u32, h: u32) -> Buf {
        let out = buf(name, w, h);
        let thumb = |key: &str| clip.thumb.as_ref().and_then(|t| t.get(key));
        let still = Moment { pos: thumb("pos").and_then(serde_json::Value::as_f64).unwrap_or(0.2), t: 1.3 };
        let effects = thumb("fx").and_then(serde_json::Value::as_bool).unwrap_or(false);
        self.clip(clip, playing.unwrap_or(still), playing.map_or(0.2, |_| self.rt.beat), &out, [&out.like("ta"), &out.like("tb")], LayerSize::default(), effects);
        out
    }

    /// A clip by itself, as large as the composition, for a picture file.
    pub fn snapshot(&mut self, clip: &Clip, at: Moment, w: u32, h: u32) -> Buf {
        let out = buf("snap", w, h);
        self.clip(clip, at, self.rt.beat, &out, [&buf("snapA", w, h), &buf("snapB", w, h)], LayerSize::default(), true);
        out
    }

    // ---------- output screens ----------
    /// The picture a slice shows (manual: Slice Routing): the composition, one layer or group (before the
    /// composition's effects), the preview, or another screen.
    fn slice_source(&mut self, sl: &Slice, comp_buf: &Buf, done: &[(&str, Buf)]) -> Buf {
        let (comp, beat) = (self.comp, self.rt.beat);
        let id = sl.source.id.as_deref().unwrap_or("");
        let found = match &*sl.source.kind {
            "layer" => comp.layers.iter().position(|l| l.id == id).map(|li| {
                let out = comp_buf.like(format!("route:{id}"));
                self.layer(li, beat, &out, "S");
                out
            }),
            "group" => comp.groups.iter().position(|g| g.id == id).map(|g| self.group(g, comp_buf.w, comp_buf.h, beat)),
            "preview" => Some(comp_buf.like("preview")),
            "screen" => done.iter().find(|d| d.0 == id).map(|d| d.1.clone()),
            _ => None,
        };
        found.unwrap_or_else(|| comp_buf.clone())
    }

    /// One screen: its slices, then the output masks, then the colour adjustment.
    fn one_screen(&mut self, s: &Screen, name: &str, comp_buf: &Buf, w: u32, h: u32, done: &[(&str, Buf)], test_card: bool) -> Buf {
        let mut out = buf(format!("screen{name}"), w, h);
        self.clear(&out, [0.0, 0.0, 0.0, 1.0]);
        let size = [s.width, s.height];
        if s.enabled {
            for sl in s.slices.iter().filter(|sl| sl.enabled) {
                let from = self.slice_source(sl, comp_buf, done);
                self.slice(&out, s, sl, &from);
            }
            for m in s.masks.iter().filter(|m| m.enabled && m.points.len() >= 3) {
                let to = out.like(format!("screenM{name}{}", if out.name.ends_with('a') { 'b' } else { 'a' }));
                let n = m.points.len().min(16) as i32;
                self.pass("smask", &to, &[("uScreen", V::Fs(&size)), ("uPoly", V::Points(&m.points)), ("uPolyN", V::I(n)), ("uPolyInv", V::B(m.invert))], &[("uTex", out.tex())]);
                out = to;
            }
        }
        if s.brightness != 0.0 || [s.contrast, s.red, s.green, s.blue, s.opacity].iter().any(|v| *v != 1.0) || test_card {
            let to = out.like(format!("screenAdj{name}"));
            let bc = [s.brightness, s.contrast, s.opacity, f64::from(u8::from(test_card))];
            self.pass("sadj", &to, &[("uBC", V::Fs(&bc)), ("uRGB", V::Fs(&[s.red, s.green, s.blue])), ("uScreen", V::Fs(&size))], &[("uTex", out.tex())]);
            out = to;
        }
        out
    }

    /// Output screen `index` at w × h, after the screens its slices take their picture from.
    pub fn screen(&mut self, index: usize, comp_buf: &Buf, w: u32, h: u32, test_card: bool) -> Buf {
        let screens = self.screens;
        let target = &screens[index];
        let mut done: Vec<(&str, Buf)> = Vec::new();
        for id in target.slices.iter().filter(|sl| sl.source.kind == "screen").filter_map(|sl| sl.source.id.as_deref()) {
            let Some(j) = screens.iter().position(|s| s.id == id).filter(|j| *j != index && done.iter().all(|d| d.0 != id)) else { continue };
            // an input screen is drawn at composition size, since slices read it in composition pixels
            let b = self.one_screen(&screens[j], &format!("in{j}"), comp_buf, comp_buf.w, comp_buf.h, &done, false);
            done.push((id, b));
        }
        self.one_screen(target, &index.to_string(), comp_buf, w, h, &done, test_card)
    }

    /// The test card over the composition.
    pub fn card(&mut self, comp_buf: &Buf) -> Buf {
        let (to, size) = (comp_buf.like("card"), [self.comp.width, self.comp.height]);
        self.pass("sadj", &to, &[("uBC", V::Fs(&[0.0, 1.0, 1.0, 1.0])), ("uRGB", V::Fs(&[1.0; 3])), ("uScreen", V::Fs(&size))], &[("uTex", comp_buf.tex())]);
        to
    }

    /// The picture behind the Advanced Output editor: what a slice takes its input from, or the finished screen.
    pub fn editor(&mut self, view: &View, comp_buf: &Buf, finished: impl FnOnce(&mut Self) -> Buf) -> Buf {
        let screens = self.screens;
        let from = if view.input {
            let slice = screens[view.screen].slices.get(view.slice.unwrap_or(usize::MAX));
            let other = slice.filter(|sl| sl.source.kind == "screen").and_then(|sl| screens.iter().enumerate().find(|(i, s)| *i != view.screen && Some(&s.id) == sl.source.id.as_ref()));
            match (other, slice) {
                (Some((_, s)), _) => self.one_screen(s, "edit", comp_buf, comp_buf.w, comp_buf.h, &[], false),
                (None, Some(sl)) => self.slice_source(sl, comp_buf, &[]),
                (None, None) => comp_buf.clone(),
            }
        } else {
            finished(self)
        };
        let k = (1920.0 / f64::from(from.w)).min(1.0);
        let out = buf("edit", (f64::from(from.w) * k).round() as u32, (f64::from(from.h) * k).round() as u32);
        self.copy(&from, &out);
        out
    }

    /// The composition, small, for the lights to take their colours from.
    pub fn lights(&mut self, comp_buf: &Buf) {
        self.copy(comp_buf, &buf("lights", LIGHTS.0, LIGHTS.1));
    }

    /// One slice, drawn over what the screen already holds.
    fn slice(&mut self, out: &Buf, screen: &Screen, s: &Slice, from: &Buf) {
        let inverse = if s.warp.is_none() { inverse_square_to_quad(&s.corners) } else { None };
        if s.warp.is_none() && inverse.is_none() {
            return;
        }
        let (so, poly) = (&s.soft, s.poly.as_deref().unwrap_or(&[]));
        let flip = [s.flip_h, s.flip_v].map(|f| f64::from(u8::from(f)));
        let mut values = vec![
            ("uInput", V::Fs(&s.input)),
            ("uGain", V::F(s.brightness)),
            ("uSoftOn", V::B(so.enabled)),
            ("uBlack", V::F(so.black)),
            ("uFlip", V::Fs(&flip)),
            ("uRot", V::F(s.rotation * std::f64::consts::PI / 180.0)),
            ("uPoly", V::Points(poly)),
            ("uPolyN", V::I(poly.len().min(16) as i32)),
            ("uPolyInv", V::B(s.poly_invert)),
        ];
        let (comp, size) = ([self.comp.width, self.comp.height], [screen.width, screen.height]);
        let (edges, soft) = ([so.left, so.right, so.top, so.bottom], [so.power, so.luminance, so.gamma]);
        values.extend([("uComp", V::Fs(&comp[..])), ("uScreen", V::Fs(&size)), ("uSoftLRTB", V::Fs(&edges)), ("uSoft", V::Fs(&soft))]);
        values.extend(inverse.as_ref().map(|m| ("uInv", V::M(m))));
        let before = self.msg.ops.len();
        self.pass(if s.warp.is_some() { "sliceMesh" } else { "slice" }, out, &values, &[("uTex", from.tex())]);
        let Some(op) = self.msg.ops.get_mut(before) else { return };
        op.l = true;
        if let Some(warp) = &s.warp {
            // screen pixels -> clip space (top-left origin, so y is turned over)
            let vertices = warp.mesh().into_iter().map(|[x, y, s, t]| [((f64::from(x) / size[0]) * 2.0 - 1.0) as f32, (1.0 - (f64::from(y) / size[1]) * 2.0) as f32, s, t]).collect();
            self.meshes.push((before, vertices));
        }
    }
}

#[cfg(test)]
#[path = "compose_tests.rs"]
mod tests;
