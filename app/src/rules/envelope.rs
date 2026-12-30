//! Keyframe envelopes for parameter animation: an envelope maps a phase 0..1 to a value 0..1 through keyframes
//! with easing between them. The points are sorted by x; ease and curve describe the segment that STARTS there.
use super::mix;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

pub const EASES: &[&str] = &["linear", "in", "out", "inout", "hold"];
pub const CURVES: &[&str] = &["linear", "quad", "cubic", "expo", "sine", "circ", "back", "bounce", "elastic"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
    pub ease: String,
    pub curve: String,
}

impl Default for Point {
    fn default() -> Self {
        pt(0.0, 0.0, "linear", "linear")
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    pub points: Vec<Point>,
}

fn pt(x: f64, y: f64, ease: &str, curve: &str) -> Point {
    Point { x, y, ease: ease.into(), curve: curve.into() }
}

/// 0..1; not a number counts as 0.
pub fn clamp01(v: f64) -> f64 {
    if v > 0.0 {
        v.min(1.0)
    } else {
        0.0
    }
}

fn bounce_out(t: f64) -> f64 {
    let (n, d) = (7.5625, 2.75);
    let (from, up) = if t < 1.0 / d {
        (0.0, 0.0)
    } else if t < 2.0 / d {
        (1.5 / d, 0.75)
    } else if t < 2.5 / d {
        (2.25 / d, 0.9375)
    } else {
        (2.625 / d, 0.984375)
    };
    let t = t - from;
    n * t * t + up
}

/// The ease-in form of every curve; out and inout are derived from it. None: a straight line.
fn ease_in(curve: &str, t: f64) -> Option<f64> {
    Some(match curve {
        "quad" => t * t,
        "cubic" => t * t * t,
        "expo" if t <= 0.0 => 0.0,
        "expo" => 2f64.powf(10.0 * t - 10.0),
        "sine" => 1.0 - ((t * PI) / 2.0).cos(),
        "circ" => 1.0 - (1.0 - t * t).sqrt(),
        "back" => 2.70158 * t * t * t - 1.70158 * t * t,
        "bounce" => 1.0 - bounce_out(1.0 - t),
        "elastic" if t <= 0.0 => 0.0,
        "elastic" if t >= 1.0 => 1.0,
        "elastic" => -(2f64.powf(10.0 * t - 10.0)) * (((10.0 * t - 10.75) * 2.0 * PI) / 3.0).sin(),
        _ => return None,
    })
}

/// Progress at t (0..1): 0 at the start and 1 at the end (back and elastic overshoot in between). "hold" stays
/// at 0; a linear ease or curve, or an unknown name, is a straight line.
pub fn ease(ease: &str, curve: &str, t: f64) -> f64 {
    let f = |t| ease_in(curve, t);
    match ease {
        "hold" => Some(0.0),
        "in" => f(t),
        "out" => f(1.0 - t).map(|v| 1.0 - v),
        "inout" if t < 0.5 => f(2.0 * t).map(|v| v / 2.0),
        "inout" => f(2.0 - 2.0 * t).map(|v| 1.0 - v / 2.0),
        _ => None,
    }
    .unwrap_or(t)
}

impl Default for Envelope {
    fn default() -> Self {
        Self::of(&[(0.0, 0.0, "linear", "linear"), (1.0, 1.0, "linear", "linear")])
    }
}

impl Envelope {
    pub fn of(points: &[(f64, f64, &str, &str)]) -> Self {
        Envelope { points: points.iter().map(|p| pt(p.0, p.1, p.2, p.3)).collect() }
    }

    /// Value 0..1 at `phase`. Overshooting curves are clamped to 0..1.
    pub fn eval(&self, phase: f64) -> f64 {
        let x = clamp01(phase);
        let Some(first) = self.points.first() else { return x };
        let Some(i) = self.points.iter().rposition(|p| p.x <= x) else { return first.y };
        let a = &self.points[i];
        match self.points.get(i + 1) {
            Some(b) if a.ease != "hold" => clamp01(a.y + (b.y - a.y) * ease(&a.ease, &a.curve, (x - a.x) / (b.x - a.x))),
            _ => a.y,
        }
    }

    /// Inserts a point, keeping the first and last points at the ends; the new point takes over the ease and
    /// curve of the segment it splits. Returns its index.
    pub fn add(&mut self, x: f64, y: f64) -> usize {
        let x = clamp01(x);
        let n = self.points.len();
        let mut i = self.points.iter().take_while(|p| p.x <= x).count();
        if n >= 2 {
            i = i.clamp(1, n - 1);
        }
        let from = self.points.get(i.saturating_sub(1)).cloned().unwrap_or_default();
        self.points.insert(i, Point { x, y: clamp01(y), ..from });
        i
    }

    /// Removes a point between the ends; the first and last points always stay. Was a point removed?
    pub fn remove(&mut self, i: usize) -> bool {
        let inside = i > 0 && i < self.points.len().saturating_sub(1);
        if inside {
            self.points.remove(i);
        }
        inside
    }

    /// Moves a point: x stays between its neighbours, the first point stays at 0 and the last at 1.
    pub fn move_point(&mut self, i: usize, x: f64, y: f64) -> Option<&Point> {
        let last = self.points.len().checked_sub(1)?;
        if i > last {
            return None;
        }
        self.points[i].x = if i == 0 {
            0.0
        } else if i == last {
            1.0
        } else {
            clamp01(x).max(self.points[i - 1].x).min(self.points[i + 1].x)
        };
        self.points[i].y = clamp01(y);
        Some(&self.points[i])
    }
}

/// Small deterministic generator: the same number always gives the same value 0..1.
fn hash01(n: i64) -> f64 {
    mix((n as u32).wrapping_mul(0x9e37_79b1).wrapping_add(0x6d2b_79f5))
}

fn steps(n: usize, y: impl Fn(usize) -> f64) -> Envelope {
    let mut points: Vec<Point> = (0..n).map(|i| pt(i as f64 / n as f64, y(i), "hold", "linear")).collect();
    points.push(pt(1.0, y(n - 1), "linear", "linear"));
    Envelope { points }
}

pub const PRESETS: &[&str] = &["Linear", "Ease In", "Ease Out", "Ease In-Out", "Triangle", "Square", "Saw Down", "Sine", "Steps 4", "Steps 8", "Random Steps"];

/// A fresh copy of a named envelope (an unknown name gives the straight line).
pub fn preset(name: &str) -> Envelope {
    let end = |y| (1.0, y, "linear", "linear");
    match name {
        "Ease In" => Envelope::of(&[(0.0, 0.0, "in", "cubic"), end(1.0)]),
        "Ease Out" => Envelope::of(&[(0.0, 0.0, "out", "cubic"), end(1.0)]),
        "Ease In-Out" => Envelope::of(&[(0.0, 0.0, "inout", "cubic"), end(1.0)]),
        "Triangle" => Envelope::of(&[(0.0, 0.0, "linear", "linear"), (0.5, 1.0, "linear", "linear"), end(0.0)]),
        "Square" => Envelope::of(&[(0.0, 1.0, "hold", "linear"), (0.5, 0.0, "hold", "linear"), end(0.0)]),
        "Saw Down" => Envelope::of(&[(0.0, 1.0, "linear", "linear"), end(0.0)]),
        // Sine in-out easing up and down is exactly (1 - cos(2*pi*x)) / 2.
        "Sine" => Envelope::of(&[(0.0, 0.0, "inout", "sine"), (0.5, 1.0, "inout", "sine"), end(0.0)]),
        "Steps 4" => steps(4, |i| i as f64 / 3.0),
        "Steps 8" => steps(8, |i| i as f64 / 7.0),
        "Random Steps" => steps(8, |i| super::round(hash01(i as i64 + 1977) * 1000.0) / 1000.0),
        _ => Envelope::default(),
    }
}

/// What drives an animation right now, and how it runs.
#[derive(Clone, Debug)]
pub struct Driver<'a> {
    pub time: f64,
    pub duration: f64,
    pub beat: f64,
    pub beats: f64,
    pub clip_pos: f64,
    pub level: f64,
    pub dial: f64,
    pub direction: i32,
    pub play_mode: &'a str,
    pub seed: i32,
}

impl Default for Driver<'_> {
    fn default() -> Self {
        Driver { time: 0.0, duration: 1.0, beat: 0.0, beats: 4.0, clip_pos: 0.0, level: 0.0, dial: 0.0, direction: 1, play_mode: "loop", seed: 0 }
    }
}

/// Turns a driver into a phase 0..1. The running drivers (timeline, bpm) follow the play mode: "loop" wraps,
/// "bounce" goes back and forth, "once" stops at 1, "random" holds a new value each cycle. The positional ones
/// (clip, audio, dashboard) are already 0..1. Direction -1 mirrors the result.
pub fn phase_for(mode: &str, d: &Driver) -> f64 {
    let raw = match mode {
        "timeline" => Some(d.time / d.duration),
        "bpm" => Some(d.beat / d.beats),
        _ => None,
    };
    let phase = match raw {
        Some(raw) => {
            let raw = if raw.is_finite() { raw } else { 0.0 };
            let cycle = raw.floor();
            let frac = raw - cycle;
            match d.play_mode {
                "once" => clamp01(raw),
                "bounce" if cycle as i64 & 1 == 1 => 1.0 - frac,
                "random" => hash01(cycle as i64 + i64::from(d.seed.wrapping_mul(0x85eb_ca6b_u32 as i32))),
                _ => frac,
            }
        }
        None => clamp01(match mode {
            "clip" => d.clip_pos,
            "audio" => d.level,
            _ => d.dial,
        }),
    };
    if d.direction < 0 {
        1.0 - phase
    } else {
        phase
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() <= 1e-9, "{a} != {b}");
    }
    fn env(p: &[(f64, f64, &str, &str)]) -> Envelope {
        Envelope::of(p)
    }
    fn sorted(e: &Envelope) -> bool {
        e.points.windows(2).all(|w| w[0].x <= w[1].x)
    }
    fn xy(e: &Envelope, i: usize) -> (f64, f64) {
        (e.points[i].x, e.points[i].y)
    }
    fn distinct(v: impl IntoIterator<Item = f64>) -> usize {
        v.into_iter().map(f64::to_bits).collect::<HashSet<_>>().len()
    }

    #[test]
    fn default_envelope_is_a_linear_ramp() {
        let e = Envelope::default();
        assert_eq!(e, env(&[(0.0, 0.0, "linear", "linear"), (1.0, 1.0, "linear", "linear")]));
        for p in [0.0, 0.25, 0.5, 1.0] {
            near(e.eval(p), p);
        }
        assert_eq!(serde_json::from_str::<Envelope>(&serde_json::to_string(&e).unwrap()).unwrap(), e);
    }

    #[test]
    fn evaluation_clamps_the_phase_and_handles_missing_envelopes() {
        let e = env(&[(0.2, 0.3, "linear", "linear"), (0.8, 0.9, "linear", "linear")]);
        assert_eq!(e.eval(0.0), 0.3); // before the first point
        assert_eq!(e.eval(1.0), 0.9); // after the last point
        assert_eq!(e.eval(-5.0), 0.3);
        assert_eq!(e.eval(5.0), 0.9);
        near(e.eval(0.5), 0.6);
        let none = Envelope { points: vec![] };
        assert_eq!((none.eval(0.4), none.eval(2.0), none.eval(-1.0)), (0.4, 1.0, 0.0));
        assert_eq!(Envelope::default().eval(f64::NAN), 0.0);
        let one: Envelope = serde_json::from_str(r#"{"points":[{"x":0.5,"y":0.7}]}"#).unwrap();
        assert_eq!(one.eval(0.9), 0.7);
    }

    #[test]
    fn every_ease_and_curve_runs_from_0_to_1() {
        for curve in CURVES {
            for e in ["linear", "in", "out", "inout"] {
                assert!(ease(e, curve, 0.0).abs() < 1e-6 && (ease(e, curve, 1.0) - 1.0).abs() < 1e-6, "{e} {curve}");
                assert!((0..=100).all(|i| ease(e, curve, f64::from(i) / 100.0).is_finite()), "{e} {curve}");
            }
        }
    }

    #[test]
    fn curves_without_overshoot_only_rise_and_stay_within_0_to_1() {
        for curve in ["linear", "quad", "cubic", "expo", "sine", "circ"] {
            for e in ["in", "out", "inout"] {
                let mut prev = ease(e, curve, 0.0);
                for i in 1..=200 {
                    let v = ease(e, curve, f64::from(i) / 200.0);
                    assert!(v >= prev - 1e-12 && v >= -1e-12 && v <= 1.0 + 1e-12, "{e} {curve} at {i}");
                    prev = v;
                }
            }
        }
    }

    #[test]
    fn eases_have_the_expected_shape() {
        assert_eq!(ease("linear", "cubic", 0.3), 0.3); // a linear ease ignores the curve
        assert_eq!(ease("in", "linear", 0.3), 0.3); // a linear curve ignores the ease
        assert_eq!(ease("nope", "nope", 0.3), 0.3);
        near(ease("in", "quad", 0.5), 0.25);
        near(ease("out", "quad", 0.5), 0.75);
        near(ease("inout", "quad", 0.25), 0.125);
        near(ease("inout", "quad", 0.75), 0.875);
        near(ease("in", "cubic", 0.5), 0.125);
        near(ease("inout", "sine", 0.5), 0.5);
        for curve in &CURVES[1..] {
            assert!(ease("in", curve, 0.5) < 0.5, "in {curve}");
            assert!(ease("out", curve, 0.5) > 0.5, "out {curve}");
            assert!((ease("inout", curve, 0.5) - 0.5).abs() < 1e-6);
        }
        assert!(ease("in", "back", 0.3) < 0.0); // overshoots
        assert!(ease("out", "back", 0.7) > 1.0);
        assert_eq!(EASES, ["linear", "in", "out", "inout", "hold"]);
        assert_eq!(CURVES, ["linear", "quad", "cubic", "expo", "sine", "circ", "back", "bounce", "elastic"]);
    }

    #[test]
    fn values_stay_within_0_to_1_even_with_overshooting_curves() {
        for curve in ["back", "elastic", "bounce"] {
            for e in ["in", "out", "inout"] {
                let e = env(&[(0.0, 0.0, e, curve), (1.0, 1.0, "linear", "linear")]);
                assert!((0..=100).all(|i| (0.0..=1.0).contains(&e.eval(f64::from(i) / 100.0))));
            }
        }
        // The overshoot survives when the segment leaves headroom.
        assert!(env(&[(0.0, 0.4, "out", "back"), (1.0, 0.6, "linear", "linear")]).eval(0.7) > 0.6);
    }

    #[test]
    fn hold_keeps_the_value_until_the_next_point() {
        let e = env(&[(0.0, 0.2, "hold", "linear"), (0.5, 0.8, "hold", "cubic"), (1.0, 0.1, "linear", "linear")]);
        assert_eq!([0.0, 0.499, 0.5, 0.999, 1.0].map(|p| e.eval(p)), [0.2, 0.2, 0.8, 0.8, 0.1]);
        assert_eq!(ease("hold", "cubic", 0.99), 0.0);
    }

    #[test]
    fn segments_use_the_ease_of_the_point_they_start_at() {
        let e = env(&[(0.0, 0.0, "in", "quad"), (0.5, 1.0, "linear", "linear"), (1.0, 0.0, "in", "quad")]);
        near(e.eval(0.25), 0.25); // quad in at t = 0.5
        near(e.eval(0.75), 0.5); // straight back down
    }

    #[test]
    fn two_points_at_the_same_x_make_a_vertical_step() {
        let mut e = Envelope::default();
        let a = e.add(0.5, 0.2);
        assert_eq!(e.add(0.5, 0.9), a + 1);
        near(e.eval(0.25), 0.1);
        assert_eq!(e.eval(0.5), 0.9);
    }

    #[test]
    fn add_inserts_sorted_and_takes_over_the_split_segment() {
        let mut e = env(&[(0.0, 0.0, "in", "expo"), (0.5, 1.0, "hold", "linear"), (1.0, 0.0, "out", "sine")]);
        assert_eq!(e.add(0.25, 0.4), 1);
        assert_eq!(e.points[1], pt(0.25, 0.4, "in", "expo"));
        assert_eq!(e.add(0.75, 0.3), 3);
        assert_eq!(e.points[3], pt(0.75, 0.3, "hold", "linear"));
        assert!(e.points.len() == 5 && sorted(&e));
        // Out-of-range input is clamped and never displaces the end points.
        assert_eq!(e.add(2.0, 7.0), 4);
        assert_eq!(e.points[4], pt(1.0, 1.0, "hold", "linear"));
        assert_eq!(e.add(-1.0, -1.0), 1);
        assert_eq!(e.points[1], pt(0.0, 0.0, "in", "expo"));
        assert!(sorted(&e));
        assert_eq!(e.points[0].ease, "in");
        assert_eq!(e.points.last(), Some(&pt(1.0, 0.0, "out", "sine")));
    }

    #[test]
    fn remove_never_drops_the_end_points() {
        let mut e = Envelope::default();
        assert!(!e.remove(0) && !e.remove(1));
        let i = e.add(0.5, 0.9);
        assert!(!e.remove(0) && !e.remove(2) && !e.remove(7) && !e.remove(usize::MAX));
        assert_eq!(e.points.len(), 3);
        assert!(e.remove(i));
        assert_eq!(e, Envelope::default());
    }

    #[test]
    fn move_clamps_between_neighbours_and_pins_the_end_points() {
        let mut e = Envelope::default();
        e.add(0.3, 0.5);
        e.add(0.6, 0.5);
        e.move_point(1, 0.9, 2.0);
        assert_eq!(xy(&e, 1), (0.6, 1.0));
        e.move_point(2, 0.1, -3.0);
        assert_eq!(xy(&e, 2), (0.6, 0.0));
        e.move_point(1, 0.45, 0.25);
        assert_eq!(xy(&e, 1), (0.45, 0.25));
        e.move_point(0, 0.5, 0.7);
        assert_eq!(xy(&e, 0), (0.0, 0.7));
        let last = e.move_point(3, 0.2, 0.1).unwrap();
        assert_eq!((last.x, last.y), (1.0, 0.1));
        assert!(sorted(&e));
        assert!(e.move_point(9, 0.5, 0.5).is_none());
        assert_eq!(e.points.len(), 4);
    }

    #[test]
    fn presets_are_well_formed_and_stay_within_0_to_1() {
        assert_eq!(PRESETS.len(), 11);
        for name in PRESETS {
            let e = preset(name);
            assert!(e.points.len() >= 2 && xy(&e, 0).0 == 0.0 && e.points.last().unwrap().x == 1.0 && sorted(&e), "{name}");
            assert!(e.points.iter().all(|p| EASES.contains(&&*p.ease) && CURVES.contains(&&*p.curve) && (0.0..=1.0).contains(&p.y)), "{name}");
            assert!((0..100).all(|i| (0.0..=1.0).contains(&e.eval(f64::from(i) / 99.0))), "{name}");
            assert_eq!(serde_json::from_str::<Envelope>(&serde_json::to_string(&e).unwrap()).unwrap(), e, "{name}");
        }
    }

    #[test]
    fn preset_shapes() {
        let at = |name, p| preset(name).eval(p);
        near(at("Linear", 0.3), 0.3);
        assert!(at("Ease In", 0.5) < 0.5 && at("Ease Out", 0.5) > 0.5);
        near(at("Ease In-Out", 0.5), 0.5);
        assert!(at("Ease In-Out", 0.25) < 0.25 && at("Ease In-Out", 0.75) > 0.75);
        near(at("Triangle", 0.25), 0.5);
        near(at("Triangle", 0.5), 1.0);
        near(at("Triangle", 1.0), 0.0);
        assert_eq!([0.0, 0.49, 0.5, 0.99].map(|p| at("Square", p)), [1.0, 1.0, 0.0, 0.0]);
        near(at("Saw Down", 0.25), 0.75);
        for i in 0..=50 {
            let x = f64::from(i) / 50.0;
            near(at("Sine", x), (1.0 - (2.0 * PI * x).cos()) / 2.0);
        }
        assert_eq!([0.0, 0.2, 0.25, 0.5, 0.75, 0.99, 1.0].map(|p| at("Steps 4", p)), [0.0, 0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0, 1.0, 1.0]);
        assert_eq!(distinct((0..80).map(|i| at("Steps 8", f64::from(i) / 80.0))), 8);
        assert!(distinct((0..8).map(|i| at("Random Steps", (f64::from(i) + 0.5) / 8.0))) >= 6);
        assert_eq!(at("Random Steps", 0.01), at("Random Steps", 0.12)); // constant within a step
    }

    #[test]
    fn a_preset_is_a_copy_that_can_be_edited() {
        let mut e = preset("Triangle");
        e.add(0.25, 1.0);
        assert_eq!(e.points.len(), 4);
        assert_eq!(preset("Triangle").points.len(), 3);
    }

    #[test]
    fn each_mode_reads_its_driver() {
        let d = Driver::default;
        near(phase_for("timeline", &Driver { time: 2.5, duration: 10.0, ..d() }), 0.25);
        near(phase_for("bpm", &Driver { beat: 6.0, beats: 8.0, ..d() }), 0.75);
        near(phase_for("bpm", &Driver { beat: 1.0, ..d() }), 0.25); // one bar by default
        assert_eq!(phase_for("clip", &Driver { clip_pos: 0.4, ..d() }), 0.4);
        assert_eq!(phase_for("audio", &Driver { level: 0.7, ..d() }), 0.7);
        assert_eq!(phase_for("dashboard", &Driver { dial: 0.9, ..d() }), 0.9);
        // Positional drivers are clamped, not wrapped: a dial at 1 stays at 1.
        assert_eq!(phase_for("dashboard", &Driver { dial: 1.0, ..d() }), 1.0);
        assert_eq!(phase_for("clip", &Driver { clip_pos: 1.0, ..d() }), 1.0);
        assert_eq!(phase_for("audio", &Driver { level: 1.8, ..d() }), 1.0);
        assert_eq!(phase_for("audio", &Driver { level: -0.2, ..d() }), 0.0);
        assert_eq!(phase_for("dashboard", &d()), 0.0);
        assert_eq!(phase_for("timeline", &Driver { time: 3.0, duration: 0.0, ..d() }), 0.0);
        assert_eq!(phase_for("timeline", &d()), 0.0);
    }

    #[test]
    fn play_modes() {
        let seeded = |time, play_mode, seed| phase_for("timeline", &Driver { time, duration: 4.0, play_mode, seed, ..Driver::default() });
        let tl = |time, mode| seeded(time, mode, 0);
        for (t, want) in [(1.0, 0.25), (5.0, 0.25), (4.0, 0.0), (-1.0, 0.75)] {
            near(tl(t, "loop"), want);
        }
        for (t, want) in [(1.0, 0.25), (5.0, 0.75), (4.0, 1.0), (7.0, 0.25), (9.0, 0.25)] {
            near(tl(t, "bounce"), want);
        }
        assert_eq!([1.0, 4.0, 99.0, -3.0].map(|t| tl(t, "once")), [0.25, 1.0, 1.0, 0.0]);
        // random: constant within a cycle, a new value each cycle, always the same for a seed
        assert_eq!(tl(0.1, "random"), tl(3.9, "random"));
        assert_eq!(seeded(4.1, "random", 3), seeded(7.9, "random", 3));
        let cycles: Vec<f64> = (0..50).map(|i| tl(f64::from(i) * 4.0 + 1.0, "random")).collect();
        assert!(cycles.iter().all(|v| (0.0..1.0).contains(v)));
        assert!(distinct(cycles) >= 45);
        assert_ne!(seeded(1.0, "random", 1), seeded(1.0, "random", 2));
        // the same rules drive bpm
        near(phase_for("bpm", &Driver { beat: 5.0, play_mode: "bounce", ..Driver::default() }), 0.75);
        assert_eq!(phase_for("bpm", &Driver { beat: 9.0, play_mode: "once", ..Driver::default() }), 1.0);
    }

    #[test]
    fn direction_backward_mirrors_the_phase() {
        let back = Driver { direction: -1, duration: 4.0, ..Driver::default() };
        near(phase_for("timeline", &Driver { time: 1.0, ..back.clone() }), 0.75);
        near(phase_for("timeline", &Driver { time: 5.0, play_mode: "bounce", ..back.clone() }), 0.25);
        assert_eq!(phase_for("timeline", &Driver { time: 9.0, play_mode: "once", ..back.clone() }), 0.0);
        near(phase_for("dashboard", &Driver { dial: 0.2, ..back.clone() }), 0.8);
        near(phase_for("clip", &Driver { clip_pos: 0.2, ..Driver::default() }), 0.2);
        let random = Driver { beat: 3.0, play_mode: "random", seed: 5, ..back };
        near(phase_for("bpm", &random), 1.0 - phase_for("bpm", &Driver { direction: 1, ..random.clone() }));
    }
}
