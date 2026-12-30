//! Advanced Output: screens, slices, warp grids, and the geometry for drawing and picking them.
use super::constants as K;
use super::types::Comp;
use super::uid;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub type Pt = [f64; 2];

/// What a slice shows: "composition", "layer" / "group" / "screen" (by id) or "preview".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SliceSource {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoftEdge {
    pub enabled: bool,
    pub left: f64,
    pub right: f64,
    pub top: f64,
    pub bottom: f64,
    pub power: f64,
    pub luminance: f64,
    pub gamma: f64,
    pub black: f64,
}

impl Default for SoftEdge {
    fn default() -> Self {
        SoftEdge { enabled: false, left: 0.0, right: 0.0, top: 0.0, bottom: 0.0, power: K::SOFT_POWER, luminance: K::SOFT_LUMINANCE, gamma: K::SOFT_GAMMA, black: 0.0 }
    }
}

/// A warp grid of cols × rows cells; the points go row by row, top-left first, in screen pixels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Warp {
    /// "Linear" or "Bezier"
    pub mode: String,
    pub cols: usize,
    pub rows: usize,
    pub points: Vec<Pt>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Slice {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub source: SliceSource,
    /// x, y, width, height
    pub input: [f64; 4],
    pub flip_h: bool,
    pub flip_v: bool,
    /// Degrees, of the input.
    pub rotation: f64,
    /// Polygon slice / slice mask, inside the slice's own square.
    pub poly: Option<Vec<Pt>>,
    pub poly_invert: bool,
    /// Top left, top right, bottom right, bottom left.
    pub corners: [Pt; 4],
    /// Replaces the four corners.
    pub warp: Option<Warp>,
    pub brightness: f64,
    pub soft: SoftEdge,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Slice {
    fn default() -> Self {
        Slice {
            id: uid(),
            name: "Slice".into(),
            enabled: true,
            source: SliceSource { kind: "composition".into(), id: None },
            input: [0.0; 4],
            flip_h: false,
            flip_v: false,
            rotation: 0.0,
            poly: None,
            poly_invert: false,
            corners: [[0.0; 2]; 4],
            warp: None,
            brightness: 1.0,
            soft: SoftEdge::default(),
            extra: Map::new(),
        }
    }
}

/// An output mask, in screen pixels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mask {
    #[serde(default = "uid")]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub invert: bool,
    pub points: Vec<Pt>,
}

fn yes() -> bool {
    true
}

/// A light over the composition (dmx.rs).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fixture {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// First channel, from 1.
    pub address: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Screen {
    pub id: String,
    pub name: String,
    /// "Output", "Virtual" or "DMX"
    #[serde(rename = "type")]
    pub kind: String,
    pub enabled: bool,
    pub width: f64,
    pub height: f64,
    pub opacity: f64,
    /// Colour adjustments: an offset, and gains around 1.
    pub brightness: f64,
    pub contrast: f64,
    pub red: f64,
    pub green: f64,
    pub blue: f64,
    /// Name of the monitor it goes full screen on.
    pub display: Option<String>,
    pub masks: Vec<Mask>,
    pub slices: Vec<Slice>,
    pub fixtures: Vec<Fixture>,
    pub universe: u16,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Screen {
    fn default() -> Self {
        Screen {
            id: uid(),
            name: "Screen".into(),
            kind: "Output".into(),
            enabled: true,
            width: K::COMP_W,
            height: K::COMP_H,
            opacity: 1.0,
            brightness: 0.0,
            contrast: 1.0,
            red: 1.0,
            green: 1.0,
            blue: 1.0,
            display: None,
            masks: vec![],
            slices: vec![],
            fixtures: vec![],
            universe: 0,
            extra: Map::new(),
        }
    }
}

impl Slice {
    /// A slice of the whole composition, filling w × h pixels.
    pub fn new(name: &str, w: f64, h: f64, comp: &Comp) -> Self {
        Slice { name: name.into(), input: [0.0, 0.0, comp.width, comp.height], corners: [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]], ..Self::default() }
    }

    /// The slice's four corners as a warp grid of cols × rows cells. A slice that is warped already keeps its shape.
    pub fn make_warp(&self, mode: &str, cols: usize, rows: usize) -> Warp {
        let [tl, tr, br, bl] = self.corners;
        let at = |u, v| match &self.warp {
            Some(old) => old.point(u, v),
            None => lerp(lerp(tl, tr, u), lerp(bl, br, u), v),
        };
        let points = (0..=rows).flat_map(|j| (0..=cols).map(move |i| (i as f64 / cols as f64, j as f64 / rows as f64))).map(|(u, v)| at(u, v)).collect();
        Warp { mode: mode.into(), cols, rows, points }
    }

    /// The outline on the screen (for drawing and picking).
    pub fn outline(&self) -> Vec<Pt> {
        let Some(warp) = &self.warp else { return self.corners.to_vec() };
        let side = |f: fn(f64) -> Pt| (0..12).map(move |i| f(f64::from(i) / 12.0));
        let all = side(|t| [t, 0.0]).chain(side(|t| [1.0, t])).chain(side(|t| [1.0 - t, 1.0])).chain(side(|t| [0.0, 1.0 - t]));
        all.map(|[u, v]| warp.point(u, v)).collect()
    }
}

impl Screen {
    pub fn new(i: usize, comp: &Comp, kind: &str) -> Self {
        let name = match kind {
            "Virtual" => "Virtual Screen",
            "DMX" => "Lumiverse",
            _ => "Screen",
        };
        let slices = if kind == "DMX" { vec![] } else { vec![Slice::new("Slice 1", comp.width, comp.height, comp)] };
        Screen { name: format!("{name} {}", i + 1), kind: kind.into(), width: comp.width, height: comp.height, slices, ..Self::default() }
    }
}

/// Saved output setups, with what older ones don't have filled in.
pub fn open_screens(saved: Value, comp: &Comp) -> Result<Vec<Screen>, String> {
    let has = |v: &Value, key: &str| v.get(key).is_some_and(|x| !x.is_null());
    let read = |e: serde_json::Error| format!("The output setup can't be read: {e}");
    let list = saved.as_array().cloned().unwrap_or_default();
    list.into_iter()
        .enumerate()
        .map(|(i, v)| {
            let mut s: Screen = serde_json::from_value(v.clone()).map_err(read)?;
            let base = Screen::new(i, comp, &s.kind);
            if !has(&v, "name") {
                s.name = base.name;
            }
            if !has(&v, "width") {
                s.width = base.width;
            }
            if !has(&v, "height") {
                s.height = base.height;
            }
            let saved_slices = v.get("slices").and_then(Value::as_array).into_iter().flatten();
            for (sl, v) in s.slices.iter_mut().zip(saved_slices) {
                let base = Slice::new("", s.width, s.height, comp);
                if !has(v, "input") {
                    sl.input = base.input;
                }
                if !has(v, "corners") {
                    sl.corners = base.corners;
                }
            }
            Ok(s)
        })
        .collect()
}

// ---------- geometry ----------
fn lerp(p: Pt, q: Pt, t: f64) -> Pt {
    [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]
}

/// A smooth curve through p1 and p2 (Catmull-Rom).
fn catmull([p0, p1, p2, p3]: [f64; 4], t: f64) -> f64 {
    0.5 * (2.0 * p1 + (-p0 + p2) * t + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t * t + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t * t * t)
}

impl Warp {
    fn at(&self, i: isize, j: isize) -> Pt {
        let (i, j) = (i.clamp(0, self.cols as isize) as usize, j.clamp(0, self.rows as isize) as usize);
        self.points[j * (self.cols + 1) + i]
    }

    /// Like `at`, but one step outside the grid goes on in a straight line, so the outline passes through the outer points.
    fn beyond(&self, i: isize, j: isize) -> Pt {
        let (ci, cj) = (i.clamp(0, self.cols as isize), j.clamp(0, self.rows as isize));
        let p = self.at(ci, cj);
        if (ci, cj) == (i, j) {
            return p;
        }
        let q = self.at(ci + (ci - i).signum(), cj + (cj - j).signum());
        [2.0 * p[0] - q[0], 2.0 * p[1] - q[1]]
    }

    /// Where the point (u, v) of the slice goes, in screen pixels. Linear: straight between grid points; Bezier: a
    /// smooth curve through them.
    pub fn point(&self, u: f64, v: f64) -> Pt {
        let inside = |v: f64, n: usize| (v * n as f64).max(0.0).min(n as f64 - 1e-9);
        let (fu, fv) = (inside(u, self.cols), inside(v, self.rows));
        let (i, j) = (fu.floor() as isize, fv.floor() as isize);
        let (a, b) = (fu.fract(), fv.fract());
        if self.mode != "Bezier" {
            return lerp(lerp(self.at(i, j), self.at(i + 1, j), a), lerp(self.at(i, j + 1), self.at(i + 1, j + 1), a), b);
        }
        let grid = [-1, 0, 1, 2].map(|dj| [-1, 0, 1, 2].map(|di| self.beyond(i + di, j + dj)));
        [0, 1].map(|k| catmull(grid.map(|row| catmull(row.map(|p| p[k]), a)), b))
    }

    /// Triangles for drawing: [x, y, s, t] per corner, x and y in screen pixels.
    pub fn mesh(&self) -> Vec<[f32; 4]> {
        let sub = if self.mode == "Bezier" { 8 } else { 4 };
        let (nu, nv) = (self.cols * sub, self.rows * sub);
        let mut grid = Vec::with_capacity((nu + 1) * (nv + 1));
        for j in 0..=nv {
            for i in 0..=nu {
                let (s, t) = (i as f64 / nu as f64, j as f64 / nv as f64);
                let [x, y] = self.point(s, t);
                grid.push([x as f32, y as f32, s as f32, t as f32]);
            }
        }
        let at = |i: usize, j: usize| grid[j * (nu + 1) + i];
        (0..nv).flat_map(|j| (0..nu).flat_map(move |i| [(i, j), (i + 1, j), (i, j + 1), (i + 1, j), (i + 1, j + 1), (i, j + 1)])).map(|(i, j)| at(i, j)).collect()
    }
}

pub fn point_in_poly(x: f64, y: f64, q: &[Pt]) -> bool {
    let mut inside = false;
    for (i, [xi, yi]) in q.iter().enumerate() {
        let [xj, yj] = q[if i == 0 { q.len() - 1 } else { i - 1 }];
        if (*yi > y) != (yj > y) && x < ((xj - xi) * (y - yi)) / (yj - yi) + xi {
            inside = !inside;
        }
    }
    inside
}

/// Takes a point in screen pixels back into the unit square that `q` (TL, TR, BR, BL) is the picture of; a
/// column-major 3×3 matrix for the shaders. None for a shape without an area.
pub fn inverse_square_to_quad(q: &[Pt; 4]) -> Option<[f64; 9]> {
    let [[x0, y0], [x1, y1], [x2, y2], [x3, y3]] = *q;
    let (dx1, dx2, dy1, dy2) = (x1 - x2, x3 - x2, y1 - y2, y3 - y2);
    let (sx, sy) = (x0 - x1 + x2 - x3, y0 - y1 + y2 - y3);
    let (mut g, mut h) = (0.0, 0.0);
    let den = dx1 * dy2 - dx2 * dy1;
    if (sx.abs() > 1e-6 || sy.abs() > 1e-6) && den.abs() > 1e-9 {
        g = (sx * dy2 - dx2 * sy) / den;
        h = (dx1 * sy - sx * dy1) / den;
    }
    let m = [x1 - x0 + g * x1, x3 - x0 + h * x3, x0, y1 - y0 + g * y1, y3 - y0 + h * y3, y0, g, h, 1.0];
    let (a, b, c) = (m[4] * m[8] - m[5] * m[7], m[5] * m[6] - m[3] * m[8], m[3] * m[7] - m[4] * m[6]);
    let det = m[0] * a + m[1] * b + m[2] * c;
    if det.abs() < 1e-9 {
        return None;
    }
    let inv = [
        [a, m[2] * m[7] - m[1] * m[8], m[1] * m[5] - m[2] * m[4]],
        [b, m[0] * m[8] - m[2] * m[6], m[2] * m[3] - m[0] * m[5]],
        [c, m[1] * m[6] - m[0] * m[7], m[0] * m[4] - m[1] * m[3]],
    ];
    Some(std::array::from_fn(|i| inv[i % 3][i / 3] / det))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn near(p: Pt, q: Pt) -> bool {
        (p[0] - q[0]).abs() < 1e-6 && (p[1] - q[1]).abs() < 1e-6
    }

    #[test]
    fn a_warp_grid_starts_as_the_four_corner_shape_and_bends_when_a_point_moves() {
        let mut sl = Slice::new("S", 1000.0, 500.0, &Comp::default());
        sl.corners = [[100.0, 50.0], [900.0, 50.0], [900.0, 450.0], [100.0, 450.0]];
        for mode in ["Linear", "Bezier"] {
            sl.warp = None;
            let mut w = sl.make_warp(mode, 2, 2);
            assert_eq!(w.points.len(), 9);
            assert!(near(w.point(0.0, 0.0), [100.0, 50.0]) && near(w.point(1.0, 1.0), [900.0, 450.0]) && near(w.point(0.5, 0.5), [500.0, 250.0]), "{mode}");
            assert!(near(w.point(0.25, 0.75), [300.0, 350.0]), "{mode} is flat before any point moves");
            w.points[4] = [560.0, 250.0]; // push the middle point right
            assert!(near(w.point(0.5, 0.5), [560.0, 250.0]));
            assert!(w.point(0.25, 0.5)[0] > 300.0);
            let mesh = w.mesh();
            assert!(mesh.len() % 6 == 0 && mesh.iter().flatten().all(|v| v.is_finite()));
            sl.warp = Some(w);
            assert!(near(sl.make_warp(mode, 4, 4).points[12], [560.0, 250.0]), "a finer grid keeps the shape");
        }
        assert!(point_in_poly(500.0, 250.0, &sl.outline()) && !point_in_poly(50.0, 250.0, &sl.outline()));
    }

    #[test]
    fn older_output_setups_get_the_new_slice_and_screen_fields() {
        let old = json!([{ "id": "a", "name": "Screen 1", "enabled": true, "width": 1280, "height": 720, "opacity": 1, "slices": [{
            "id": "s", "name": "Slice 1", "enabled": true, "input": [0, 0, 1280, 720], "corners": [[0, 0], [1280, 0], [1280, 720], [0, 720]], "brightness": 1,
            "soft": { "enabled": false, "left": 0, "right": 0, "top": 0, "bottom": 0, "power": 2, "luminance": 0.5, "gamma": 2.2 } }] }]);
        let s = &open_screens(old, &Comp::default()).unwrap()[0];
        assert_eq!(s.kind, "Output");
        assert!(s.masks.is_empty());
        assert_eq!(s.slices[0].source.kind, "composition");
        assert_eq!(s.slices[0].soft.black, 0.0);
    }

    #[test]
    fn the_shader_matrix_takes_the_corners_back_to_the_unit_square() {
        let q = [[10.0, 5.0], [90.0, 0.0], [110.0, 60.0], [0.0, 40.0]];
        let m = inverse_square_to_quad(&q).unwrap();
        for (p, want) in q.iter().zip([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]) {
            let [x, y, w] = [0, 1, 2].map(|r| m[r] * p[0] + m[r + 3] * p[1] + m[r + 6]);
            assert!(near([x / w, y / w], want));
        }
        assert!(inverse_square_to_quad(&[[1.0, 1.0]; 4]).is_none());
    }
}
