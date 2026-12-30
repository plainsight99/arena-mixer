//! The six sound effects (names from Arena's list; what the dials do is the same as in 0.4.1, the reverb is built anew).
use std::f32::consts::TAU;

type Frame = [f32; 2];

/// Room is made for this many frames a second.
const FASTEST: f32 = 96000.0;

/// A line of sound that can be read a while later.
struct Line {
    data: Vec<Frame>,
    at: usize,
}

impl Line {
    fn new(seconds: f32) -> Line {
        Line { data: vec![[0.0; 2]; (seconds * FASTEST) as usize + 4], at: 0 }
    }

    /// What went in `d` frames ago.
    fn read(&self, d: f32) -> Frame {
        let n = self.data.len();
        let d = d.clamp(1.0, (n - 2) as f32);
        let (i, f) = (d as usize, d.fract());
        let (a, b) = (self.data[(self.at + n - i) % n], self.data[(self.at + n - i - 1) % n]);
        [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]
    }

    fn write(&mut self, v: Frame) {
        self.data[self.at] = v;
        self.at = (self.at + 1) % self.data.len();
    }
}

enum Kind {
    Filter { x: [Frame; 2], y: [Frame; 2] },
    Delay { line: Line, time: Option<f32> },
    Distortion,
    Bitcrusher,
    Flanger { line: Line, phase: f32 },
    Reverb(Box<Reverb>),
}

pub struct Fx {
    kind: Kind,
}

impl Fx {
    /// None for an effect that isn't known.
    pub fn new(kind: &str) -> Option<Fx> {
        let kind = match kind {
            "Filter" => Kind::Filter { x: Default::default(), y: Default::default() },
            "Delay" => Kind::Delay { line: Line::new(1.3), time: None },
            "Distortion" => Kind::Distortion,
            "Bitcrusher" => Kind::Bitcrusher,
            "Flanger" => Kind::Flanger { line: Line::new(0.02), phase: 0.0 },
            "Reverb" => Kind::Reverb(Box::new(Reverb::new())),
            _ => return None,
        };
        Some(Fx { kind })
    }

    /// `v`: the values of the dials; `rate`: frames a second.
    pub fn run(&mut self, sound: &mut [Frame], v: [f32; 3], rate: f64) {
        let rate = (rate as f32).min(FASTEST);
        match &mut self.kind {
            Kind::Filter { x, y } => {
                let hz = (40.0 * 500f32.powf(v[0])).min(rate * 0.49);
                let (sin, cos) = (TAU * hz / rate).sin_cos();
                // the resonance is in decibels
                let alpha = sin / (2.0 * 10f32.powf((0.5 + v[1] * 18.0) / 20.0));
                let (edge, sign) = if v[2] > 0.5 { (1.0 + cos, -1.0) } else { (1.0 - cos, 1.0) };
                let (b0, b1, a0, a1, a2) = (edge / 2.0, edge * sign, 1.0 + alpha, -2.0 * cos, 1.0 - alpha);
                for s in sound {
                    let new = [0, 1].map(|c| (b0 * (s[c] + x[1][c]) + b1 * x[0][c] - a1 * y[0][c] - a2 * y[1][c]) / a0);
                    (*x, *y) = ([*s, x[0]], [new, y[0]]);
                    *s = new;
                }
            }
            Kind::Delay { line, time } => {
                let to = (0.02 + v[0] * 1.2) * rate;
                let time = time.get_or_insert(to);
                let feedback = v[1].min(0.95);
                for s in sound {
                    // turning the dial glides like a tape
                    *time += (to - *time) * 0.0005;
                    let late = line.read(*time);
                    line.write([0, 1].map(|c| s[c] + late[c] * feedback));
                    *s = [0, 1].map(|c| s[c] + late[c] * v[2]);
                }
            }
            Kind::Distortion => {
                let k = 1.0 + v[0] * 60.0;
                sound.iter_mut().flatten().for_each(|s| *s = (s.clamp(-1.0, 1.0) * k).tanh() / k.tanh());
            }
            Kind::Bitcrusher => {
                let steps = (1.0 + ((1.0 - v[0]) * 9.0).round()).exp2(); // 10 bits down to 1
                sound.iter_mut().flatten().for_each(|s| *s = (s.clamp(-1.0, 1.0) * steps).round() / steps);
            }
            Kind::Flanger { line, phase } => {
                let (step, feedback) = ((0.05 + v[0] * 5.0) / rate, v[2].min(0.95));
                for s in sound {
                    *phase = (*phase + step).fract();
                    let late = line.read((0.005 + (*phase * TAU).sin() * v[1] * 0.004) * rate);
                    line.write([0, 1].map(|c| s[c] + late[c] * feedback));
                    *s = [0, 1].map(|c| s[c] + late[c]);
                }
            }
            Kind::Reverb(r) => r.run(sound, v[0], v[1], rate),
        }
    }
}

/// Eight echoes of different lengths side by side, then four that blur them (Schroeder and Moorer's reverb).
struct Reverb {
    combs: [Line; 8],
    dull: [Frame; 8],
    blurs: [Line; 4],
}

/// Seconds; no two of them share a rhythm.
const COMBS: [f32; 8] = [0.0253, 0.0269, 0.0290, 0.0307, 0.0322, 0.0338, 0.0353, 0.0367];
const BLURS: [f32; 4] = [0.0126, 0.0100, 0.0077, 0.0051];
/// The right side is a little longer, so the room has width.
const WIDE: f32 = 0.0005;

impl Reverb {
    fn new() -> Reverb {
        Reverb { combs: COMBS.map(|t| Line::new(t + 2.0 * WIDE)), dull: Default::default(), blurs: BLURS.map(|t| Line::new(t + 2.0 * WIDE)) }
    }

    fn run(&mut self, sound: &mut [Frame], size: f32, mix: f32, rate: f32) {
        // the time in which the room falls silent (by 60 dB)
        let silent = 0.9 * (0.3 + size * 4.0);
        let feedback = COMBS.map(|t| 10f32.powf(-3.0 * t / silent));
        let loud: f32 = feedback.iter().map(|f| 1.0 / (1.0 - f * f)).sum();
        let gain = 1.0 / loud.sqrt();
        let both = |line: &Line, t: f32| [line.read((t * rate).round())[0], line.read(((t + WIDE) * rate).round())[1]];
        for s in sound {
            let mut wet = [0.0; 2];
            for (i, line) in self.combs.iter_mut().enumerate() {
                let late = both(line, COMBS[i]);
                for c in 0..2 {
                    // high notes die away sooner, as they do in a room
                    self.dull[i][c] = late[c] * 0.8 + self.dull[i][c] * 0.2;
                    wet[c] += late[c];
                }
                line.write([0, 1].map(|c| s[c] * gain + self.dull[i][c] * feedback[i]));
            }
            for (line, t) in self.blurs.iter_mut().zip(BLURS) {
                let late = both(line, t);
                let new = [0, 1].map(|c| wet[c] + late[c] * 0.5);
                line.write(new);
                wet = [0, 1].map(|c| late[c] - new[c] * 0.5);
            }
            *s = [0, 1].map(|c| s[c] * (1.0 - mix * 0.5) + wet[c] * mix);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48000.0;

    fn tone(hz: f32, n: usize) -> Vec<Frame> {
        (0..n).map(|i| [(TAU * hz * i as f32 / 48000.0).sin() * 0.5; 2]).collect()
    }

    fn loud(s: &[Frame]) -> f32 {
        (s.iter().map(|f| f[0] * f[0]).sum::<f32>() / s.len() as f32).sqrt()
    }

    fn run(kind: &str, mut s: Vec<Frame>, v: [f32; 3]) -> Vec<Frame> {
        let mut fx = Fx::new(kind).unwrap();
        s.chunks_mut(300).for_each(|part| fx.run(part, v, RATE));
        s
    }

    #[test]
    fn the_filter_lets_through_what_it_should() {
        let through = |hz, v| loud(&run("Filter", tone(hz, 48000), v)[24000..]) / loud(&tone(hz, 48000));
        // dial 0.5: 894 Hz
        assert!((through(100.0, [0.5, 0.0, 0.0]) - 1.0).abs() < 0.05 && through(8000.0, [0.5, 0.0, 0.0]) < 0.03);
        assert!((through(8000.0, [0.5, 0.0, 1.0]) - 1.0).abs() < 0.05 && through(100.0, [0.5, 0.0, 1.0]) < 0.03);
        assert!(through(894.0, [0.5, 1.0, 0.0]) > 6.0, "resonance");
    }

    #[test]
    fn echoes_come_when_and_as_loud_as_they_should() {
        let mut click = vec![[0.0; 2]; 48000];
        click[0] = [1.0; 2];
        let s = run("Delay", click.clone(), [0.1, 0.5, 0.4]);
        let at = ((0.02 + 0.12) * 48000.0) as usize;
        let near = |i: usize| s[i - 2..i + 3].iter().map(|f| f[0]).sum::<f32>();
        assert!((near(at) - 0.4).abs() < 0.01 && (near(at * 2) - 0.2).abs() < 0.01, "{} {}", near(at), near(at * 2));
        assert_eq!(s[at / 2], [0.0; 2]);

        // the reverb dies away, faster in a small room, and is different left and right
        let room = |size| run("Reverb", click.clone(), [size, 1.0, 0.0]);
        let (small, large) = (room(0.0), room(0.5));
        let end = |s: &[Frame]| loud(&s[24000..36000]);
        assert!(loud(&small[1000..12000]) > 0.001 && end(&small) < 0.00002 && end(&large) > 0.0002, "{} {} {}", loud(&small[1000..12000]), end(&small), end(&large));
        assert!(large.iter().any(|f| f[0] != f[1]));
    }

    #[test]
    fn nothing_grows_without_end() {
        for (kind, dials) in crate::rules::constants::AUDIO_EFFECTS {
            // every dial right up
            let v = std::array::from_fn(|i| dials.get(i).map_or(0.0, |d| d.3 as f32));
            let s = run(kind, tone(440.0, 48000 * 6), v);
            let top = s.iter().flatten().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(top.is_finite() && top < 40.0 && top > 0.001, "{kind}: {top}");
        }
        assert!(Fx::new("Something else").is_none());
    }
}
