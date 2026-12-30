//! The scenes in testdata: recorded drawing steps and pictures of 0.4.1's WebGL renderer (`git show
//! v0.4.1:app/tests/frames.mjs`), against what is made here.
use super::*;
use crate::rules::model::LayerState;
use crate::rules::types::Defaults;
use serde_json::Value;

pub(crate) struct Scene {
    pub name: String,
    pub comp: Comp,
    pub rt: Runtime,
    pub screens: Vec<Screen>,
    pub test_card: bool,
    pub saved: Value,
}

pub(crate) fn shaders() -> HashMap<String, Shader> {
    serde_json::from_str(include_str!("engine/shaders.json")).unwrap()
}

pub(crate) fn scenes() -> Vec<Scene> {
    let kept = concat!(env!("CARGO_MANIFEST_DIR"), "/src/testdata/frames.json");
    let path = std::env::var("FRAMES").unwrap_or_else(|_| kept.into());
    let all: Vec<Value> = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    all.into_iter().map(scene).collect()
}

fn scene(saved: Value) -> Scene {
    let comp = crate::rules::model::open(saved["comp"].clone(), &Defaults::default()).unwrap();
    let playing = |v: &Value, row: usize| {
        let n = |k: &str| v[k].as_u64().map(|n| n as usize);
        Some(Playing {
            deck: 0,
            col: n("col")?,
            row: n("row").unwrap_or(row),
            clip_id: v["clipId"].as_str()?.into(),
            pos: v["pos"].as_f64()?,
            t: v["t"].as_f64().unwrap_or(0.0),
            dir: 1,
            loops: 0,
            gspeed: 1.0,
            loop_start: None,
            played: 0.0,
            held: false,
        })
    };
    let mut rt = Runtime::new(&comp);
    rt.beat = saved["rt"]["beat"].as_f64().unwrap();
    rt.clock = saved["rt"]["clock"].as_f64().unwrap();
    rt.layers = saved["rt"]["layers"].as_array().unwrap().iter().enumerate().map(|(i, l)| {
        let leaving = &l["leaving"];
        LayerState {
            playing: playing(&l["playing"], i),
            leaving: playing(leaving, i).map(|play| Leaving { play, progress: leaving["progress"].as_f64().unwrap(), blend: leaving["blend"].as_str().map(Into::into) }),
            last_level: None,
        }
    }).collect();
    Scene { name: saved["name"].as_str().unwrap().into(), comp, rt, screens: serde_json::from_value(saved["screens"].clone()).unwrap(), test_card: saved["testCard"] == true, saved }
}

/// Pictures as the recorder makes them up: the size is in the path.
pub(crate) struct Made;

impl Pictures for Made {
    fn clip(&mut self, clip: &Clip, _: Moment, _: f64) -> Option<Picture> {
        let s = &clip.source;
        let name = if s.str("path").is_empty() { s.str("text") } else { s.str("path") };
        let (w, rest) = name.trim_start_matches('/').split_once('x')?;
        let h: String = rest.chars().take_while(char::is_ascii_digit).collect();
        Some(Picture { id: format!("m:{}", clip.id), w: w.parse().ok()?, h: h.parse().ok()?, premultiplied: rest[h.len()..].starts_with('p') })
    }
    fn words(&mut self, e: &Effect, v: [f64; 4], w: u32, h: u32) -> Option<String> {
        Some(format!("w:{}:{w}x{h}:{}", e.id, v.map(|v| format!("{v:.4}")).join(",")))
    }
}

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()).collect()
}

/// The first number that differs. Both programs round differently in the last digits of a sine or a division.
fn number_off(a: &[u8], b: &[u8]) -> Option<String> {
    let word = |s: &[u8], i: usize| std::array::from_fn(|k| s.get(i * 4 + k).copied().unwrap_or(0));
    (0..a.len().max(b.len()).div_ceil(4)).find_map(|i| {
        let (x, y): ([u8; 4], [u8; 4]) = (word(a, i), word(b, i));
        let (f, g) = (f32::from_le_bytes(x), f32::from_le_bytes(y));
        (x != y && !((f - g).abs() <= 1e-5 * f.abs().max(1e-3))).then(|| format!("number {i}: JavaScript {f}, Rust {g}"))
    })
}

#[test]
fn the_same_drawing_steps_as_the_javascript_renderer() {
    let shaders = shaders();
    let (mut n, mut failed) = (0, Vec::new());
    for sc in scenes() {
        let view = &sc.saved["view"];
        let (w, h) = (view["W"].as_u64().unwrap() as u32, view["H"].as_u64().unwrap() as u32);
        let mut made = Made;
        let mut c = Composer::new(&sc.comp, &sc.rt, &sc.screens, &shaders, &mut made);
        let whole = c.composition(w, h);
        let p = &view["preview"];
        let at = |k: &str| p[k].as_u64().unwrap() as usize;
        let what = match p["type"].as_str() {
            Some("clip") => Some(Selection::Clip(at("layer"), at("col"))),
            Some("layer") => Some(Selection::Layer(at("layer"))),
            Some("group") => Some(Selection::Group(p["group"].as_str().unwrap().into())),
            Some(_) => Some(Selection::Comp),
            None => None,
        };
        if let Some(what) = what {
            let at = Moment { pos: view["at"]["pos"].as_f64().unwrap(), t: view["at"]["t"].as_f64().unwrap() };
            c.preview(&what, at, &whole);
        }
        if let Some(t) = view["thumb"].as_array() {
            let clip = clip_at(&sc.comp, 0, t[0].as_u64().unwrap() as usize, t[1].as_u64().unwrap() as usize).unwrap();
            c.thumbnail(clip, "thumb".into(), None, 192, 108);
        }
        for (i, s) in sc.screens.iter().enumerate() {
            let (w, h) = if sc.screens.len() == 1 { (w, h) } else { (s.width as u32, s.height as u32) };
            c.screen(i, &whole, w, h, sc.test_card);
        }
        let (msg, blob) = c.finish();
        let want = sc.saved["steps"].as_array().unwrap();
        n += want.len();
        let off = want.iter().zip(&msg.ops).enumerate().find_map(|(i, (js, op))| {
            let tex: Vec<Value> = op.x.iter().map(|x| x.as_ref().and_then(|x| x.f.clone().or(x.m.clone())).into()).collect();
            let head = serde_json::json!([op.k, op.t, op.w, op.h, tex]);
            let js_head = Value::from(js.as_array().unwrap()[..5].to_vec());
            if head != js_head {
                return Some(format!("step {i}: JavaScript {js_head}, Rust {head}"));
            }
            if op.l != js.get(6).is_some() {
                return Some(format!("step {i}: drawn over the picture before it: Rust {}", op.l));
            }
            let size = shaders[op.k.as_ref().unwrap()].size as usize;
            let mesh = op.mesh.as_ref().map_or(&[][..], |m| &blob[m.at..][..m.n as usize * 16]);
            number_off(&bytes(js[5].as_str().unwrap()), &blob[op.u as usize..][..size]).or_else(|| number_off(&bytes(js[6].as_str().unwrap_or("")), mesh)).map(|d| format!("step {i} {js_head} {d}"))
        });
        let off = off.or_else(|| (want.len() != msg.ops.len()).then(|| format!("JavaScript takes {} steps, Rust {}", want.len(), msg.ops.len())));
        failed.extend(off.map(|o| format!("{}: {o}", sc.name)));
    }
    println!("{n} steps compared");
    assert!(failed.is_empty(), "{} scenes differ\n{}", failed.len(), failed[..failed.len().min(12)].join("\n"));
}

// ---------- pictures ----------
const W: usize = 1280;
const H: usize = 720;
/// The kept pictures are averages of 8 × 8 pixels.
const SMALL: usize = 8;

/// Draws the scenes on the graphics card: name and RGBA pixels, top row first.
fn drawn(deep: bool) -> Vec<(String, Vec<u8>)> {
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).expect("a graphics card");
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let mut core = crate::engine::core::Core::with(adapter, device, queue, None);
    let shaders = shaders();
    shaders.iter().for_each(|(k, s)| core.add_shader(k, s.clone()));
    let scenes = scenes().into_iter().filter(|s| s.saved["picture"] == true);
    scenes.map(|sc| {
        let mut made = Made;
        let mut c = Composer::new(&sc.comp, &sc.rt, &sc.screens, &shaders, &mut made);
        let mut b = c.composition(W as u32, H as u32);
        if !sc.screens.is_empty() {
            b = c.screen(0, &b, W as u32, H as u32, sc.test_card);
        }
        let (mut msg, blob) = c.finish();
        msg.deep = deep;
        msg.grab = Some(b.name);
        // every scene starts without the last frames of the one before (Trails)
        core.targets.clear();
        let px = core.draw(&msg, &blob).unwrap().unwrap();
        (sc.name, px[8..].to_vec())
    }).collect()
}

/// Averages of SMALL × SMALL pixels, for each of the four channels.
fn small(px: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(W * H * 4 / SMALL / SMALL);
    for y in 0..H / SMALL {
        for x in 0..W / SMALL {
            for k in 0..4 {
                let sum: u32 = (0..SMALL * SMALL).map(|i| u32::from(px[((y * SMALL + i / SMALL) * W + x * SMALL + i % SMALL) * 4 + k])).sum();
                out.push((sum / (SMALL * SMALL) as u32) as u8);
            }
        }
    }
    out
}

fn read_png(path: &std::path::Path) -> (Vec<u8>, usize) {
    let mut d = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()));
    d.set_transformations(png::Transformations::EXPAND);
    let mut r = d.read_info().unwrap();
    let mut px = vec![0; r.output_buffer_size().unwrap()];
    let info = r.next_frame(&mut px).unwrap();
    (px, info.color_type.samples())
}

/// (mean difference, largest difference)
fn off(a: &[u8], b: &[u8]) -> (f64, u8) {
    assert_eq!(a.len(), b.len());
    let d = || a.iter().zip(b).map(|(x, y)| x.abs_diff(*y));
    (d().map(f64::from).sum::<f64>() / a.len() as f64, d().max().unwrap_or(0))
}

const KEPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/testdata/pictures.png");

/// The pictures of 0.4.1's web renderer (made small) against the ones drawn here.
#[test]
fn the_same_pictures_as_the_web_renderer() {
    let drawn = drawn(false);
    let (kept, _) = read_png(KEPT.as_ref());
    let one = W * H * 4 / SMALL / SMALL;
    assert_eq!(kept.len(), one * drawn.len());
    let bad: Vec<String> = drawn.iter().zip(kept.chunks(one)).filter_map(|((name, px), want)| {
        let (mean, most) = off(&small(px), want);
        // that one's words were drawn by the browser; src/words.rs has tests of its own
        (name != "effect Text Block" && (mean > 0.5 || most > 6)).then(|| format!("{name}: mean {mean:.2}, largest {most}"))
    }).collect();
    assert!(bad.is_empty(), "{} pictures differ\n{}", bad.len(), bad.join("\n"));
}

/// But for three: Dodge divides by next to nothing where a layer is fully bright, so a trace of colour that 8 bits
/// round away counts there, and Posterize has a colour of the test picture right on the edge of a step.
#[test]
fn sixteen_bits_give_the_same_pictures() {
    let bad: Vec<String> = drawn(false).iter().zip(drawn(true)).filter_map(|((name, a), (_, b))| {
        let (mean, most) = off(&small(a), &small(&b));
        let edge = ["blend Dodge", "blend 50 Dodge", "effect Posterize"].contains(&&**name);
        (!edge && (mean > 0.5 || most > 6)).then(|| format!("{name}: mean {mean:.2}, largest {most}"))
    }).collect();
    assert!(bad.is_empty(), "{} pictures differ\n{}", bad.len(), bad.join("\n"));
}
