//! Lines of text for the corner of an output window: Show FPS and Show Display Info.
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Rect, Transform};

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

/// The lines, `px` high, each on a dark bar: width, height and pixels (colours multiplied by the alpha).
pub fn draw(lines: &[String], px: f32) -> Option<(u32, u32, Vec<u8>)> {
    let face = ttf_parser::Face::parse(include_bytes!("../assets/fonts/Inter-Medium.ttf"), 0).ok()?;
    let k = px / f32::from(face.units_per_em());
    let glyphs = |line: &str| line.chars().map(|c| face.glyph_index(c).unwrap_or_default()).map(|g| (g, f32::from(face.glyph_hor_advance(g).unwrap_or(0)) * k)).collect::<Vec<_>>();
    let all: Vec<_> = lines.iter().map(|l| glyphs(l)).collect();
    let wide = |l: &[(ttf_parser::GlyphId, f32)]| l.iter().map(|g| g.1).sum::<f32>() + px;
    let w = all.iter().map(|l| wide(l)).fold(0.0, f32::max);
    let mut to = Pixmap::new(w.ceil() as u32, (all.len() as f32 * px * 1.4).ceil() as u32)?;
    let paint = |c| Paint { anti_alias: true, shader: tiny_skia::Shader::SolidColor(c), ..Default::default() };
    for (i, line) in all.iter().enumerate() {
        let top = i as f32 * px * 1.4;
        to.fill_rect(Rect::from_xywh(0.0, top, wide(line), px * 1.3)?, &paint(Color::from_rgba8(0, 0, 0, 153)), Transform::identity(), None);
        let (mut x, base) = (px / 2.0, top + px);
        for (g, step) in line {
            let mut o = Outline(PathBuilder::new());
            if face.outline_glyph(*g, &mut o).is_some() {
                if let Some(p) = o.0.finish() {
                    to.fill_path(&p, &paint(Color::from_rgba8(0x81, 0xfe, 0xd2, 255)), FillRule::Winding, Transform::from_row(k, 0.0, 0.0, -k, x, base), None);
                }
            }
            x += step;
        }
    }
    Some((to.width(), to.height(), to.take()))
}
