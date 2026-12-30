//! Draws text clips and the Text Block effect: letter by letter from the fonts of this computer. Rules in
//! rules/text.rs. A Text Block is one block; in a Text Animator every character, line or word (Range) has its own
//! opacity, scale, place, rotation, outline and glow, and runs its animations a little later than the one before.
use crate::rules::anim::Moment;
use crate::rules::constants as K;
use crate::rules::types::{Anims, Source};
use fontdb::{Database, Family, Query, Stretch, Style, Weight, ID};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, OnceLock};
use tiny_skia::{BlendMode, Color, FillRule, FilterQuality, LineJoin, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Rect, Stroke, Transform};

/// Something to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Words {
    pub source: Source,
    pub anims: Anims,
    pub w: u32,
    pub h: u32,
    /// The pixels of one unit of the settings.
    pub unit: f64,
    /// The clip's time in seconds and beats, for text that moves.
    pub time: f64,
    pub beat: f64,
    /// Beats a second.
    pub bps: f64,
    pub pos: f64,
}

impl Words {
    /// Whether it looks different a moment later though no setting changes.
    pub fn moves(&self) -> bool {
        self.anims.iter().any(|(k, a)| k.starts_with("source.") && matches!(&*a.mode, "timeline" | "bpm"))
    }
}

/// The settings of an element, and what they are when they aren't there.
const ELEMENT: [(&str, f64); 10] = [("opacity", 1.0), ("scale", 1.0), ("aPosX", 0.0), ("aPosY", 0.0), ("rotation", 0.0), ("anchorX", 0.0), ("anchorY", 0.0), ("outlineWidth", 0.0), ("glowIn", 0.0), ("glowOut", 0.0)];

// ---------- fonts ----------
/// A letter in the units of its font.
struct Letter {
    path: Option<Path>,
    advance: f32,
}

struct Face {
    id: ID,
    /// The font has no slanted or no bold version of its own: it is slanted or thickened here.
    slant: bool,
    thicken: bool,
}

/// How high letters stand: units per em, and how far the middle of the letters is above the line they stand on.
#[derive(Clone, Copy)]
struct Measure {
    em: f32,
    middle: f32,
}

/// Where a letter is looked for when the chosen font doesn't have it.
const OTHERS: [&str; 12] = ["Helvetica", "Arial", "Hiragino Sans", "PingFang SC", "Apple SD Gothic Neo", "Segoe UI", "Segoe UI Symbol", "Microsoft YaHei", "Noto Sans", "Noto Sans CJK SC", "DejaVu Sans", "Arial Unicode MS"];

fn fonts() -> &'static Database {
    static ALL: OnceLock<Database> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut db = Database::new();
        db.load_system_fonts();
        db
    })
}

/// Fonts and letters that were used before.
#[derive(Default)]
pub struct Pen {
    faces: HashMap<(String, String), Option<(Arc<Face>, Measure)>>,
    letters: HashMap<(ID, char), Option<Arc<Letter>>>,
    measures: HashMap<ID, Measure>,
    others: HashMap<(char, bool), Option<ID>>,
}

struct Outline(PathBuilder);

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.0.quad_to(a, b, x, y);
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.0.cubic_to(a, b, c, d, x, y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

fn face<T>(id: ID, f: impl FnOnce(&ttf_parser::Face) -> T) -> Option<T> {
    fonts().with_face_data(id, |data, i| ttf_parser::Face::parse(data, i).ok().map(|face| f(&face)))?
}

impl Pen {
    fn face(&mut self, family: &str, style: &str) -> Option<(Arc<Face>, Measure)> {
        let key = (family.to_string(), style.to_string());
        if let Some(f) = self.faces.get(&key) {
            return f.clone();
        }
        let (bold, italic) = (style.contains("Bold"), style.contains("Italic"));
        let db = fonts();
        let found = db.query(&Query {
            families: &[Family::Name(family), Family::Name("Helvetica"), Family::Name("Arial"), Family::Name("DejaVu Sans"), Family::SansSerif],
            weight: if bold { Weight::BOLD } else { Weight::NORMAL },
            stretch: Stretch::Normal,
            style: if italic { Style::Italic } else { Style::Normal },
        });
        let found = found.or_else(|| db.faces().next().map(|f| f.id)).and_then(|id| {
            let info = db.face(id)?;
            let face = Face { id, slant: italic && info.style == Style::Normal, thicken: bold && info.weight.0 < 600 };
            Some((Arc::new(face), self.measure(id)?))
        });
        self.faces.insert(key, found.clone());
        found
    }

    fn measure(&mut self, id: ID) -> Option<Measure> {
        if let Some(m) = self.measures.get(&id) {
            return Some(*m);
        }
        let m = face(id, |f| Measure { em: f32::from(f.units_per_em()), middle: (f32::from(f.ascender()) + f32::from(f.descender())) / 2.0 })?;
        self.measures.insert(id, m);
        Some(m)
    }

    fn letter_of(&mut self, id: ID, ch: char) -> Option<Arc<Letter>> {
        self.letters.entry((id, ch)).or_insert_with(|| {
            face(id, |f| {
                let g = f.glyph_index(ch)?;
                let mut o = Outline(PathBuilder::new());
                f.outline_glyph(g, &mut o);
                Some(Arc::new(Letter { path: o.0.finish(), advance: f.glyph_hor_advance(g).map_or(0.0, f32::from) }))
            }).flatten()
        }).clone()
    }

    /// A letter from the font, or else from another one that has it.
    fn letter(&mut self, first: ID, ch: char, bold: bool) -> Option<(ID, Arc<Letter>)> {
        if let Some(l) = self.letter_of(first, ch) {
            return Some((first, l));
        }
        let other = match self.others.get(&(ch, bold)) {
            Some(o) => *o,
            None => {
                let has = |id: &ID| face(*id, |f| f.glyph_index(ch).is_some_and(|g| f.glyph_bounding_box(g).is_some())).unwrap_or(false);
                let db = fonts();
                let known = OTHERS.iter().filter_map(|n| db.query(&Query { families: &[Family::Name(n)], weight: if bold { Weight::BOLD } else { Weight::NORMAL }, ..Query::default() }));
                let found = known.chain(db.faces().map(|f| f.id)).find(has);
                *self.others.entry((ch, bold)).or_insert(found)
            }
        }?;
        Some((other, self.letter_of(other, ch)?))
    }
}

// ---------- where the letters go ----------
struct Glyph {
    path: Option<Path>,
    /// The left edge and the middle, from the middle of the block; the width.
    x: f64,
    y: f64,
    w: f64,
    line: usize,
    word: usize,
    char: usize,
}

struct Layout {
    glyphs: Vec<Glyph>,
    /// Pixels of the letters.
    px: f64,
    w: f64,
    h: f64,
    lines: usize,
    words: usize,
}

/// Block text wraps at the frame's width; animator text keeps its own lines.
fn layout(pen: &mut Pen, s: &Source, text: &str, width: f64, unit: f64, wrap: bool) -> Option<Layout> {
    let family = Some(s.str("font")).filter(|f| !f.is_empty()).unwrap_or(K::TEXT_FONT_DEFAULT);
    let (font, measure) = pen.face(family, s.str("style"))?;
    let bold = s.str("style").contains("Bold");
    let px = s.num("size").unwrap_or(1.0) * K::TEXT_PX_PER_SIZE * unit;
    let size = px.round().max(1.0);
    // Spacing X and Y are percentages of the 72 px x Size unit
    let part = |k: &str| s.num(k).unwrap_or(0.0) / 100.0 * px;
    let (sx, lh) = (part("spacingX"), px * 1.2 + part("spacingY"));
    let mut advance = |ch: char| {
        let l = pen.letter(font.id, ch, bold);
        let em = l.as_ref().and_then(|l| pen.measure(l.0)).unwrap_or(measure).em;
        let k = size / f64::from(em);
        (l.as_ref().map_or(if ch.is_control() { 0.0 } else { size * 0.5 }, |l| f64::from(l.1.advance) * k) + sx, l.and_then(|l| l.1.path.clone()), k)
    };
    let mut long = |t: &str| t.chars().map(|c| advance(c).0).sum::<f64>();
    let mut lines: Vec<String> = vec![];
    for ln in text.split('\n') {
        if !wrap {
            lines.push(ln.into());
            continue;
        }
        let mut cur = String::new();
        for w in ln.split(' ') {
            let t = if cur.is_empty() { w.to_string() } else { format!("{cur} {w}") };
            if !cur.is_empty() && long(&t) > width * 0.9 {
                lines.push(std::mem::replace(&mut cur, w.into()));
            } else {
                cur = t;
            }
        }
        lines.push(cur);
    }
    let widths: Vec<f64> = lines.iter().map(|ln| long(ln) - if ln.is_empty() { 0.0 } else { sx }).collect();
    let (w, h) = (widths.iter().copied().fold(0.0, f64::max), lines.len() as f64 * lh);
    let (mut glyphs, mut words) = (vec![], 0);
    for (li, ln) in lines.iter().enumerate() {
        let mut x = match s.num("align").unwrap_or(0.0) as i32 {
            1 => -w / 2.0,
            2 => w / 2.0 - widths[li],
            _ => -widths[li] / 2.0,
        };
        let y = -h / 2.0 + lh * (li as f64 + 0.5);
        let mut inside = false;
        for ch in ln.chars() {
            let (a, path, k) = advance(ch);
            if ch == ' ' {
                inside = false;
            } else {
                words += usize::from(!inside);
                inside = true;
                // the middle of the chosen font's letters is on the middle of the line
                let base = y + f64::from(measure.middle / measure.em) * size;
                let k = k as f32;
                let t = Transform::from_row(k, 0.0, if font.slant { k * 0.25 } else { 0.0 }, -k, x as f32, base as f32);
                glyphs.push(Glyph { path: path.and_then(|p| p.transform(t)), x, y, w: a - sx, line: li, word: words - 1, char: glyphs.len() });
            }
            x += a;
        }
    }
    if font.thicken {
        let line = Stroke { width: size as f32 / 60.0, line_join: LineJoin::Round, ..Stroke::default() };
        for g in &mut glyphs {
            g.path = g.path.take().map(|p| match p.stroke(&line, 1.0) {
                Some(edge) => join([&p, &edge]).unwrap_or(p),
                None => p,
            });
        }
    }
    Some(Layout { glyphs, px, w, h, lines: lines.len(), words })
}

fn join<'a>(paths: impl IntoIterator<Item = &'a Path>) -> Option<Path> {
    let mut all = PathBuilder::new();
    paths.into_iter().for_each(|p| all.push_path(p));
    all.finish()
}

/// A shuffle of 0..n that is always the same, for the Random order.
fn shuffled(n: usize) -> Vec<usize> {
    let mut a: Vec<usize> = (0..n).collect();
    let mut seed = (n as u32).wrapping_mul(2654435761);
    for i in (1..n).rev() {
        seed = (seed ^ (seed >> 15)).wrapping_mul(2246822519).wrapping_add(0x9e3779b9);
        a.swap(i, seed as usize % (i + 1));
    }
    a
}

// ---------- drawing ----------
fn colour(s: &str, or: Color) -> Color {
    let hex = s.trim_start_matches('#');
    match u32::from_str_radix(hex, 16) {
        Ok(v) if hex.len() == 6 => Color::from_rgba8((v >> 16) as u8, (v >> 8) as u8, v as u8, 255),
        _ => or,
    }
}

fn paint(mut c: Color, opacity: f64) -> Paint<'static> {
    c.apply_opacity(opacity.clamp(0.0, 1.0) as f32);
    let mut p = Paint { anti_alias: true, ..Paint::default() };
    p.set_color(c);
    p
}

/// Soften by `sigma` pixels: three passes of a moving average, sideways and then down.
fn blur(a: &mut [f32], w: usize, h: usize, sigma: f32) {
    let r = ((sigma * 0.94).round() as usize).max(1);
    let mut line = vec![0.0; w.max(h)];
    let mut pass = |a: &mut [f32], n: usize, at: &dyn Fn(usize) -> usize| {
        let mut sum: f32 = (0..r.min(n)).map(|i| a[at(i)]).sum();
        for i in 0..n {
            if i + r < n {
                sum += a[at(i + r)];
            }
            if i > r {
                sum -= a[at(i - r - 1)];
            }
            line[i] = sum / (2 * r + 1) as f32;
        }
        (0..n).for_each(|i| a[at(i)] = line[i]);
    };
    for _ in 0..3 {
        (0..h).for_each(|y| pass(a, w, &|i| y * w + i));
        (0..w).for_each(|x| pass(a, h, &|i| i * w + x));
    }
}

/// Shapes in one colour with a soft edge. A wide one is worked out small and enlarged, which nobody can tell.
fn soft(to: &mut Pixmap, shapes: &[&Path], t: Transform, sigma: f32, c: Color, opacity: f64, blend: BlendMode) {
    let edge = sigma * 3.0 + 2.0;
    let bounds = shapes.iter().filter_map(|p| Some((*p).clone().transform(t)?.bounds())).reduce(|a, b| Rect::from_ltrb(a.left().min(b.left()), a.top().min(b.top()), a.right().max(b.right()), a.bottom().max(b.bottom())).unwrap_or(a));
    let Some(b) = bounds else { return };
    let (x0, y0) = ((b.left() - edge).max(-edge).floor(), (b.top() - edge).max(-edge).floor());
    let (x1, y1) = ((b.right() + edge).min(to.width() as f32 + edge), (b.bottom() + edge).min(to.height() as f32 + edge));
    let f = (sigma / 2.0).floor().max(1.0);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let Some(mut small) = Pixmap::new(((x1 - x0) / f).ceil() as u32 + 1, ((y1 - y0) / f).ceil() as u32 + 1) else { return };
    let white = paint(Color::WHITE, 1.0);
    for p in shapes {
        small.fill_path(p, &white, FillRule::Winding, t.post_translate(-x0, -y0).post_scale(1.0 / f, 1.0 / f), None);
    }
    let (w, h) = (small.width() as usize, small.height() as usize);
    let mut a: Vec<f32> = small.data().chunks_exact(4).map(|p| f32::from(p[3])).collect();
    blur(&mut a, w, h, sigma / f);
    for (p, a) in small.data_mut().chunks_exact_mut(4).zip(&a) {
        p.copy_from_slice(&[c.red() * a, c.green() * a, c.blue() * a, *a].map(|v| v.round().clamp(0.0, 255.0) as u8));
        (0..3).for_each(|i| p[i] = p[i].min(p[3]));
    }
    let how = PixmapPaint { opacity: opacity.clamp(0.0, 1.0) as f32, blend_mode: blend, quality: FilterQuality::Bilinear };
    to.draw_pixmap(0, 0, small.as_ref(), &how, Transform::from_scale(f, f).post_translate(x0, y0), None);
}

/// The finished picture: RGBA, its colour multiplied by its transparency.
pub fn draw(pen: &mut Pen, job: &Words) -> Vec<u8> {
    let (w, h) = (job.w.max(1), job.h.max(1));
    let Some(mut to) = Pixmap::new(w, h) else { return vec![0; w as usize * h as usize * 4] };
    draw_into(pen, job, &mut to);
    to.take()
}

fn draw_into(pen: &mut Pen, job: &Words, to: &mut Pixmap) -> Option<()> {
    let (s, k) = (&job.source, job.unit);
    let (w, h) = (f64::from(job.w), f64::from(job.h));
    let animator = s.str("kind") == "animator";
    let run = |key: &str, lag: f64| job.anims.get(&format!("source.{key}")).cloned().map(|mut a| a.value(&Moment::at(job.time - lag, job.beat - lag * job.bps, job.pos)));
    let mut text = s.str("text");
    // Arena animates a text over its lines: only the line the value points at is there
    if let Some(i) = run("line", 0.0).filter(|_| animator) {
        let lines: Vec<&str> = text.split('\n').collect();
        text = lines[(i.max(0.0) as usize).min(lines.len() - 1)];
    }
    let all = layout(pen, s, text, w, k, !animator)?;
    let num = |key: &str, or: f64| s.num(key).unwrap_or(or);
    // Position X and Y go from the middle, Y down; a Text Block can also hold on to an edge
    let (px, py) = (num("posX", 0.0) * k, num("posY", 0.0) * k);
    let (mut ox, mut oy) = (w / 2.0, h / 2.0);
    if !animator {
        match num("valign", 0.0) as i32 {
            1 => oy = h * 0.05 + all.h / 2.0,
            2 => oy = h * 0.95 - all.h / 2.0,
            _ => {}
        }
        match num("align", 0.0) as i32 {
            1 => ox = w * 0.05 + all.w / 2.0,
            2 => ox = w * 0.95 - all.w / 2.0,
            _ => {}
        }
    }
    let range = if animator { num("range", 0.0) as i32 } else { 3 };
    let mut groups: BTreeMap<usize, Vec<&Glyph>> = BTreeMap::new();
    for g in &all.glyphs {
        groups.entry([g.char, g.line, g.word, 0][range.clamp(0, 3) as usize]).or_default().push(g);
    }
    let count = [all.glyphs.len(), all.lines, all.words, 1][range.clamp(0, 3) as usize];
    let order = num("order", 0.0) as i32;
    let rank = if order == 2 { shuffled(count) } else { vec![] };
    let late = if animator && s.0.get("animated").and_then(serde_json::Value::as_bool).unwrap_or(false) { num("delay", K::TEXT_DELAY_DEFAULT) / 1000.0 } else { 0.0 };
    let (ink, edge) = (colour(s.str("color"), Color::WHITE), colour(s.str("outlineColor"), Color::BLACK));

    for (e, glyphs) in &groups {
        let n = match order {
            1 => count - 1 - e,
            2 => rank[*e],
            _ => *e,
        };
        let lag = n as f64 * late;
        // animations over time run for each element, later by its lag; the others act on the whole text
        let v = ELEMENT.map(|(key, or)| {
            let timed = job.anims.get(&format!("source.{key}")).is_some_and(|a| matches!(&*a.mode, "timeline" | "bpm"));
            let own = animator || matches!(key, "opacity" | "outlineWidth" | "glowIn" | "glowOut");
            if !own { or } else if timed { run(key, lag).unwrap_or(or) } else { num(key, or) }
        });
        let [opacity, scale, ax, ay, rotation, anchor_x, anchor_y, outline, glow_in, glow_out] = v;
        if opacity <= 0.001 || scale <= 0.0001 {
            continue;
        }
        let Some(shape) = join(glyphs.iter().filter_map(|g| g.path.as_ref())) else { continue };
        // it turns and grows around its middle, or the anchor
        let (l, r) = (glyphs.iter().map(|g| g.x).fold(f64::MAX, f64::min), glyphs.iter().map(|g| g.x + g.w).fold(f64::MIN, f64::max));
        let (t, b) = (glyphs.iter().map(|g| g.y).fold(f64::MAX, f64::min), glyphs.iter().map(|g| g.y).fold(f64::MIN, f64::max));
        let (cx, cy) = ((l + r) / 2.0, (t + b) / 2.0);
        let (sin, cos) = (-rotation).sin_cos();
        let at = Transform::from_row((cos * scale) as f32, (sin * scale) as f32, (-sin * scale) as f32, (cos * scale) as f32, (ox + px + cx + ax * k) as f32, (oy + py + cy + ay * k) as f32)
            .pre_translate((-cx - anchor_x * k) as f32, (-cy + anchor_y * k) as f32);
        let line = Stroke { width: (outline * all.px * 0.25) as f32, line_join: LineJoin::Round, ..Stroke::default() };
        let border = (outline > 0.0).then(|| shape.stroke(&line, scale.max(1.0) as f32)).flatten();
        if glow_out > 0.0 {
            let shapes: Vec<&Path> = border.iter().chain([&shape]).collect();
            soft(to, &shapes, at, (glow_out * all.px * 0.25) as f32, ink, opacity, BlendMode::SourceOver);
        }
        if let Some(b) = &border {
            to.fill_path(b, &paint(edge, opacity), FillRule::Winding, at, None);
        }
        to.fill_path(&shape, &paint(ink, opacity), FillRule::Winding, at, None);
        if glow_in > 0.0 {
            // a soft lighter copy on top of the letters
            soft(to, &[&shape], at, (all.px * 0.08).max(1.0) as f32, Color::WHITE, opacity.min(1.0) * glow_in.min(1.0), BlendMode::SourceAtop);
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::text;
    use crate::rules::types::Clip;

    fn job(kind: &str, set: &[(&str, serde_json::Value)]) -> Words {
        let mut source = text::new_source(kind);
        set.iter().for_each(|(k, v)| source.set(k, v.clone()));
        Words { source, anims: Anims::new(), w: 1280, h: 720, unit: 1.0, time: 0.0, beat: 0.0, bps: 2.0, pos: 0.0 }
    }

    /// The box around what is drawn: left, top, right, bottom.
    fn bounds(px: &[u8], w: usize) -> Option<[usize; 4]> {
        px.chunks(4).enumerate().filter(|p| p.1[3] > 60).map(|p| [p.0 % w, p.0 / w]).fold(None, |b: Option<[usize; 4]>, [x, y]| Some(b.map_or([x, y, x, y], |b| [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)])))
    }

    fn at(j: &Words) -> [usize; 4] {
        bounds(&draw(&mut Pen::default(), j), 1280).expect("something is drawn")
    }

    #[test]
    fn text_is_where_the_settings_say() {
        let mid = |b: [usize; 4]| ((b[0] + b[2]) / 2, (b[1] + b[3]) / 2);
        let (x, y) = mid(at(&job("block", &[("text", "HHH".into())])));
        assert!(x.abs_diff(640) < 6 && y.abs_diff(360) < 8, "{x} {y}");
        let (x2, y2) = mid(at(&job("block", &[("text", "HHH".into()), ("posX", 100.into()), ("posY", (-50).into())])));
        assert_eq!((x2, y2), (x + 100, y - 50));
        let b = at(&job("block", &[("text", "HHH".into()), ("align", 1.into()), ("valign", 2.into())]));
        assert!(b[0].abs_diff(64) < 10 && b[3] > 640 && b[3] < 684, "{b:?}");
        let (one, two) = (at(&job("block", &[("text", "H".into())])), at(&job("block", &[("text", "H".into()), ("size", 2.into())])));
        assert!((two[3] - two[1]).abs_diff(2 * (one[3] - one[1])) < 4);
        // long lines of a block are wrapped, those of an animator aren't
        let long = [("text", "one two three four five six seven eight nine ten eleven twelve".into())];
        assert!(at(&job("block", &long))[3] - at(&job("block", &long))[1] > 80);
        assert!(at(&job("animator", &long))[3] - at(&job("animator", &long))[1] < 80);
        assert_eq!(bounds(&draw(&mut Pen::default(), &job("block", &[("text", "".into())])), 1280), None);
        assert_eq!(bounds(&draw(&mut Pen::default(), &job("block", &[("opacity", 0.into())])), 1280), None);
    }

    #[test]
    fn colours_outline_and_glow() {
        let pen = &mut Pen::default();
        let count = |px: &[u8], f: fn(&[u8]) -> bool| px.chunks(4).filter(|p| f(p)).count();
        let red: fn(&[u8]) -> bool = |p| p[0] > 200 && p[1] < 40 && p[3] > 200;
        let plain = draw(pen, &job("block", &[("color", "#ff0000".into())]));
        assert!(count(&plain, red) > 2000);
        assert!(plain.chunks(4).all(|p| p[0] <= p[3]), "the colour is multiplied by the transparency");
        let lined = draw(pen, &job("block", &[("color", "#ff0000".into()), ("outlineWidth", 0.5.into()), ("outlineColor", "#0000ff".into())]));
        assert!(count(&lined, |p| p[2] > 200 && p[0] < 40) > 1000 && count(&lined, red) > 2000);
        let glow = draw(pen, &job("block", &[("color", "#ff0000".into()), ("glowOut", 1.into())]));
        assert!(count(&glow, |p| p[3] > 5 && p[3] < 200) > 3 * count(&plain, |p| p[3] > 5 && p[3] < 200));
        let inner = draw(pen, &job("block", &[("color", "#ff0000".into()), ("glowIn", 1.into())]));
        assert!(inner.chunks(4).zip(plain.chunks(4)).all(|(a, b)| a[3].abs_diff(b[3]) < 3) && count(&inner, |p| p[1] > 60) > 1000);
        // letters the font doesn't have come from another one
        assert!(bounds(&draw(pen, &job("block", &[("text", "→日".into()), ("font", "Impact".into())])), 1280).is_some());
    }

    #[test]
    fn letters_appear_one_after_another() {
        let mut clip = Clip::new(text::new_source("animator"), None);
        text::apply_preset(&mut clip, "Type On & Off");
        clip.source.set("text", "HHHHHHHH");
        let mut j = Words { source: clip.source, anims: clip.anims.unwrap(), ..job("block", &[]) };
        assert!(j.moves());
        // each switches on at 0.5278 of a 2.75 s loop, 100 ms after the one before
        let mut wide = |t: f64| {
            j.time = t;
            bounds(&draw(&mut Pen::default(), &j), 1280).map_or(0, |b| b[2] - b[0])
        };
        let (a, b, c) = (wide(1.5), wide(1.8), wide(2.3));
        assert!(a > 0 && b > 2 * a && c > b, "{a} {b} {c}");
    }

    #[test]
    fn the_shuffle_holds_every_number_once() {
        for n in [0, 1, 2, 17] {
            let mut v = shuffled(n);
            v.sort();
            assert_eq!(v, (0..n).collect::<Vec<_>>());
        }
    }
}
