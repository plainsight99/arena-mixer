//! DMX output (manual: DMX Output, Fixture Editor): fixtures placed over the composition sample its colours and
//! turn them into DMX channel values.
use super::output::{Fixture, Screen};
use super::{round, uid};
use serde::{Deserialize, Serialize};

/// Colour spaces: which channels a pixel of the fixture has, in order.
pub const COLOR_SPACES: &[&str] = &["RGB", "RBG", "GRB", "GBR", "BRG", "BGR", "RGBW", "RGBA", "W", "CMY"];
/// Channel Distribution: the order in which the pixels of a fixture are numbered.
pub const DISTRIBUTIONS: &[&str] = &["Rows, left to right", "Rows, snake", "Columns, top to bottom", "Columns, snake"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FixtureType {
    pub name: String,
    pub pixels_x: usize,
    pub pixels_y: usize,
    pub color_space: String,
    pub distribution: String,
    pub gamma: f64,
}

impl FixtureType {
    fn new(name: &str, pixels_x: usize, pixels_y: usize, color_space: &str, distribution: usize, gamma: f64) -> Self {
        FixtureType { name: name.into(), pixels_x, pixels_y, color_space: color_space.into(), distribution: DISTRIBUTIONS[distribution].into(), gamma }
    }

    pub fn channels(&self) -> usize {
        self.pixels_x * self.pixels_y * self.color_space.len()
    }

    /// The pixels in the order they are sent, as (column, row).
    pub fn pixel_order(&self) -> Vec<(usize, usize)> {
        let (nx, ny) = (self.pixels_x, self.pixels_y);
        let d = DISTRIBUTIONS.iter().position(|d| *d == self.distribution).unwrap_or(0);
        // every second row or column runs back in a snake
        let turn = |back: bool, i: usize, n: usize| if back && d % 2 == 1 { n - 1 - i } else { i };
        if d >= 2 {
            (0..nx).flat_map(|c| (0..ny).map(move |r| (c, turn(c % 2 == 1, r, ny)))).collect()
        } else {
            (0..ny).flat_map(|r| (0..nx).map(move |c| (turn(r % 2 == 1, c, nx), r))).collect()
        }
    }

    /// One pixel's colour (0..1 each) as channel bytes in the fixture's colour space, with gamma correction.
    pub fn pixel_bytes(&self, [r, g, b]: [f64; 3]) -> Vec<u8> {
        let gamma = if self.gamma == 0.0 { 1.0 } else { self.gamma };
        let byte = |v: f64| round(255.0 * v.clamp(0.0, 1.0).powf(gamma)) as u8;
        let w = r.min(g).min(b);
        match &*self.color_space {
            "W" => vec![byte(0.30 * r + 0.59 * g + 0.11 * b)],
            "RGBW" => vec![byte(r - w), byte(g - w), byte(b - w), byte(w)],
            "RGBA" => vec![byte(r), byte(g), byte(b), 255],
            "CMY" => vec![byte(1.0 - r), byte(1.0 - g), byte(1.0 - b)],
            order => order.chars().map(|ch| byte(if ch == 'R' { r } else if ch == 'G' { g } else { b })).collect(),
        }
    }
}

pub fn default_types() -> Vec<FixtureType> {
    vec![
        FixtureType::new("RGB Par", 1, 1, "RGB", 0, 2.2),
        FixtureType::new("Dimmer", 1, 1, "W", 0, 2.2),
        FixtureType::new("RGBW Par", 1, 1, "RGBW", 0, 2.2),
        FixtureType::new("LED Bar 8", 8, 1, "RGB", 0, 2.2),
        FixtureType::new("LED Strip 30", 30, 1, "GRB", 0, 2.2),
        FixtureType::new("Pixel Panel 8×8", 8, 8, "RGB", 1, 2.2),
    ]
}

/// A new fixture in the middle of a composition of this size.
pub fn new_fixture(kind: &FixtureType, n: usize, width: f64, height: f64) -> Fixture {
    let w = (width * 0.4).min((kind.pixels_x as f64 * 24.0).max(40.0));
    let h = (height * 0.4).min((kind.pixels_y as f64 * 24.0).max(40.0));
    Fixture { id: uid(), name: format!("{} {n}", kind.name), kind: kind.name.clone(), x: (width - w) / 2.0, y: (height - h) / 2.0, w, h, address: 1 }
}

pub struct Universe {
    pub universe: u16,
    pub data: [u8; 512],
}

/// The DMX universes for all Lumiverse screens. `sample(x, y)` gives the composition's colour (0..1 each) at a
/// composition pixel.
pub fn build_universes(screens: &[Screen], types: &[FixtureType], mut sample: impl FnMut(f64, f64) -> [f64; 3]) -> Vec<Universe> {
    let mut out: Vec<Universe> = Vec::new();
    for s in screens.iter().filter(|s| s.kind == "DMX" && s.enabled) {
        let at = out.iter().position(|u| u.universe == s.universe).unwrap_or_else(|| {
            out.push(Universe { universe: s.universe, data: [0; 512] });
            out.len() - 1
        });
        for f in &s.fixtures {
            let Some(kind) = types.iter().find(|t| t.name == f.kind) else { continue };
            // channels past the end of the universe are left out
            let mut channels = out[at].data.iter_mut().skip(f.address.max(1) - 1);
            for (col, row) in kind.pixel_order() {
                let x = f.x + ((col as f64 + 0.5) / kind.pixels_x as f64) * f.w;
                let y = f.y + ((row as f64 + 0.5) / kind.pixels_y as f64) * f.h;
                let bytes = kind.pixel_bytes(sample(x, y).map(|v| v * s.opacity));
                // the bytes go first: zip takes from the left before it finds the right side finished
                for (b, channel) in bytes.into_iter().zip(channels.by_ref()) {
                    *channel = b;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::types::Comp;
    use super::*;

    fn kind(name: &str, x: usize, y: usize, space: &str, distribution: usize, gamma: f64) -> FixtureType {
        FixtureType::new(name, x, y, space, distribution, gamma)
    }

    #[test]
    fn pixel_order_follows_the_channel_distribution() {
        let order = |d| kind("T", 3, 2, "RGB", d, 1.0).pixel_order().iter().map(|(c, r)| format!("{c}{r}")).collect::<Vec<_>>().join(" ");
        assert_eq!(order(0), "00 10 20 01 11 21");
        assert_eq!(order(1), "00 10 20 21 11 01");
        assert_eq!(order(2), "00 01 10 11 20 21");
        assert_eq!(order(3), "00 01 11 10 20 21");
    }

    #[test]
    fn colour_spaces_and_gamma() {
        let bytes = |space, gamma, c| kind("T", 1, 1, space, 0, gamma).pixel_bytes(c);
        assert_eq!(bytes("RGB", 1.0, [1.0, 0.5, 0.0]), [255, 128, 0]);
        assert_eq!(bytes("GRB", 1.0, [1.0, 0.5, 0.0]), [128, 255, 0]);
        assert_eq!(bytes("RGBW", 1.0, [1.0; 3]), [0, 0, 0, 255]);
        assert_eq!(bytes("W", 1.0, [1.0; 3]), [255]);
        assert_eq!(bytes("CMY", 1.0, [1.0, 0.0, 0.0]), [0, 255, 255]);
        assert_eq!(bytes("RGB", 2.0, [0.5; 3]), [64, 64, 64]);
        assert_eq!(kind("T", 8, 8, "RGBW", 0, 1.0).channels(), 256);
    }

    #[test]
    fn fixtures_sample_the_picture_under_them_into_their_universe() {
        let types = [kind("Bar", 4, 1, "RGB", 0, 1.0), kind("Par", 1, 1, "RGB", 0, 1.0)];
        let fixture = |kind: &str, x, y, w, h, address| Fixture { id: uid(), name: String::new(), kind: kind.into(), x, y, w, h, address };
        let comp = Comp::default();
        let screen = |enabled, universe, fixtures| Screen { enabled, universe, fixtures, ..Screen::new(0, &comp, "DMX") };
        let screens = [
            screen(true, 3, vec![
                fixture("Bar", 0.0, 0.0, 400.0, 10.0, 1),
                fixture("Par", 900.0, 500.0, 10.0, 10.0, 100),
                fixture("Bar", 0.0, 0.0, 400.0, 10.0, 509), // runs off the end of the universe
            ]),
            screen(false, 4, vec![fixture("Par", 0.0, 0.0, 1.0, 1.0, 1)]),
            Screen::new(1, &comp, "Output"),
        ];
        let mut seen = Vec::new();
        let u = build_universes(&screens, &types, |x, y| {
            seen.push((x, y));
            [x / 400.0, 0.0, if y > 100.0 { 1.0 } else { 0.0 }] // red rises left to right, blue at the bottom
        });
        assert_eq!((u.len(), u[0].universe), (1, 3));
        assert_eq!(u[0].data[..12], [32, 0, 0, 96, 0, 0, 159, 0, 0, 223, 0, 0]);
        assert_eq!(u[0].data[99..102], [255, 0, 255]);
        assert_eq!(u[0].data[508..], [32, 0, 0, 96]);
        assert_eq!(seen[0], (50.0, 5.0));
    }
}
