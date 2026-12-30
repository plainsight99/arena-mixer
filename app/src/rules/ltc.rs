//! SMPTE timecode (manual: SMPTE): reads LTC from audio samples, makes LTC for tests, and keeps the running position.
use super::model;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub h: u32,
    pub m: u32,
    pub s: u32,
    pub f: u32,
    pub drop_frame: bool,
    pub fps: f64,
    /// Seconds since 00:00:00:00.
    pub time: f64,
}

/// Biphase-mark decoder. Feed it audio in pieces of any size.
pub struct Decoder {
    sample_rate: f64,
    pub fps: f64,
    pub locked: bool,
    /// The last 80 bits, oldest first.
    bits: VecDeque<u8>,
    /// Bits since the last sync word.
    count: u32,
    seen_sync: bool,
    /// The last 16 bits.
    sync: u16,
    /// Samples pushed so far.
    n: f64,
    last_edge: f64,
    /// Bit period estimate, in samples, and the slowest plausible one.
    period: f64,
    max_period: f64,
    /// Length of a pending first half of a "1" bit.
    half: Option<f64>,
    /// Comparator: -1 low, 1 high.
    state: i8,
    /// Envelope followers, once the first sample is in.
    range: Option<(f64, f64)>,
    decay: f64,
    /// Valid frames in a row, where the first one ended, and where the last one did.
    run: u32,
    run_start: f64,
    last_valid: f64,
}

/// 0011 1111 1111 1101
const SYNC: u16 = 0x3ffd;

impl Decoder {
    pub fn new(sample_rate: f64, fps: f64) -> Self {
        Decoder {
            sample_rate,
            fps,
            locked: false,
            bits: VecDeque::from(vec![0; 80]),
            count: 0,
            seen_sync: false,
            sync: 0,
            n: 0.0,
            last_edge: 0.0,
            period: sample_rate / (fps * 80.0),
            max_period: sample_rate / (80.0 * 24.0 * 0.5),
            half: None,
            state: 0,
            range: None,
            decay: 1.0 / (0.05 * sample_rate),
            run: 0,
            run_start: 0.0,
            last_valid: 0.0,
        }
    }

    /// Feed audio; returns the frames completed during this call.
    pub fn push(&mut self, samples: &[f32]) -> Vec<Frame> {
        let mut out = Vec::new();
        for x in samples {
            let x = f64::from(*x);
            self.n += 1.0;
            let Some((mut lo, mut hi)) = self.range else {
                self.range = Some((x, x));
                continue;
            };
            // Peak followers leak towards each other so they track level changes and DC offset; the slicing level
            // is their midpoint.
            let leak = (hi - lo) * self.decay;
            hi = (hi - leak).max(x);
            lo = (lo + leak).min(x);
            self.range = Some((lo, hi));
            let range = hi - lo;
            if range < 1e-4 {
                continue;
            }
            let (mid, slack) = ((hi + lo) / 2.0, range * 0.2);
            if self.state <= 0 && x > mid + slack {
                self.state = 1;
                out.extend(self.edge());
            } else if self.state >= 0 && x < mid - slack {
                self.state = -1;
                out.extend(self.edge());
            }
        }
        if self.n - self.last_valid > 0.5 * self.sample_rate {
            self.locked = false;
            self.run = 0;
        }
        out
    }

    /// A transition now: is the time since the previous one half a bit or a whole one? Follows the bit period.
    fn edge(&mut self) -> Option<Frame> {
        let d = self.n - self.last_edge;
        self.last_edge = self.n;
        let p = self.period;
        let half = self.half.take();
        if d > 1.45 * p {
            // A gap, or the estimate is far too short: restart from this interval.
            self.period = if d > self.max_period { self.sample_rate / (self.fps * 80.0) } else { d };
            self.bit(0)
        } else if d < 0.3 * p {
            // Far too short for a half bit: the estimate is too long.
            self.period = (2.0 * d).max(4.0);
            None
        } else if d < 0.75 * p {
            let Some(a) = half else {
                // First half of a "1": the bit is already known at its mid transition.
                self.half = Some(d);
                return self.bit(1);
            };
            // Two halves of one bit are equal; if not, the longer one was a full bit misread because the estimate
            // was too long.
            if a.min(d) / a.max(d) < 0.6 {
                self.period = a.max(d);
            } else {
                self.period += (a + d - p) * 0.1;
            }
            None
        } else {
            self.period += (d - p) * 0.1;
            self.bit(0)
        }
    }

    fn bit(&mut self, b: u8) -> Option<Frame> {
        self.bits.pop_front();
        self.bits.push_back(b);
        self.count += 1;
        self.sync = (self.sync << 1) | u16::from(b);
        if self.sync != SYNC {
            return None;
        }
        // Only a frame bracketed by two sync words exactly 80 bits apart is trusted, so the first frame after
        // (re)acquisition is never reported.
        let framed = self.count == 80 && self.seen_sync;
        self.count = 0;
        self.seen_sync = true;
        let frame = if framed { self.frame() } else { None };
        if frame.is_none() {
            self.run = 0;
        }
        frame
    }

    fn frame(&mut self) -> Option<Frame> {
        let bcd = |start: usize, len: usize| (0..len).fold(0, |v, k| v | u32::from(self.bits[start + k]) << k);
        let units = [bcd(0, 4), bcd(16, 4), bcd(32, 4), bcd(48, 4)];
        let (f, s) = (units[0] + 10 * bcd(8, 2), units[1] + 10 * bcd(24, 3));
        let (m, h) = (units[2] + 10 * bcd(40, 3), units[3] + 10 * bcd(56, 2));
        if units.iter().any(|u| *u > 9) || f > 29 || s > 59 || m > 59 || h > 23 {
            return None;
        }
        let drop_frame = self.bits[10] == 1;
        if self.run == 0 {
            self.run_start = self.n;
        }
        self.run += 1;
        self.last_valid = self.n;
        self.locked = self.run >= 2;

        // Frame rate: from the average frame duration when it matches a standard rate, otherwise (varispeed) from
        // the drop flag and frame numbers.
        let mut fps = self.fps;
        if self.run >= 2 {
            let r = self.sample_rate * f64::from(self.run - 1) / (self.n - self.run_start);
            let c = if r < 24.5 { 24.0 } else if r < 27.4 { 25.0 } else { 30.0 };
            if (r / c - 1.0).abs() < 0.015 {
                if c != 30.0 {
                    fps = c;
                } else if self.run >= 16 {
                    fps = if r < 29.985 { 29.97 } else { 30.0 };
                } else if fps != 29.97 {
                    fps = 30.0;
                }
            }
        }
        if drop_frame {
            fps = 29.97;
        }
        if f >= fps.round() as u32 {
            fps = if f >= 25 { 30.0 } else { 25.0 };
        }
        self.fps = fps;
        Some(Frame { h, m, s, f, drop_frame, fps, time: f64::from(h * 3600 + m * 60 + s) + f64::from(f) / fps })
    }
}

/// `count` frames of LTC audio in a row, starting at (hours, minutes, seconds, frames).
pub fn encode((mut h, mut m, mut s, mut f): (u32, u32, u32, u32), count: usize, sample_rate: f64, fps: f64, amplitude: f64, drop_frame: bool) -> Vec<f32> {
    let base = fps.round() as u32; // 29.97 counts 30 frames per second
    let parity = if base == 25 { 59 } else { 27 }; // polarity correction bit
    let mut levels = Vec::with_capacity(count * 160); // one entry per half bit
    let mut level = -1.0;
    for _ in 0..count {
        let mut bits = [0u32; 80];
        let mut bcd = |start: usize, len: usize, v: u32| (0..len).for_each(|k| bits[start + k] = (v >> k) & 1);
        for (at, tens_len, v) in [(0, 2, f), (16, 3, s), (32, 3, m), (48, 2, h)] {
            bcd(at, 4, v % 10);
            bcd(at + 8, tens_len, v / 10);
        }
        bcd(10, 1, u32::from(drop_frame));
        bcd(64, 16, 0xbffc); // the sync word, first bit first
        if bits.iter().sum::<u32>() % 2 == 1 {
            bits[parity] = 1; // keep every frame starting on the same polarity
        }
        for b in bits {
            level = -level; // transition at every bit boundary
            levels.push(level);
            if b == 1 {
                level = -level; // and mid-bit for a 1
            }
            levels.push(level);
        }
        f += 1;
        if f >= base {
            (f, s) = (0, s + 1);
            if s >= 60 {
                (s, m) = (0, m + 1);
                if m >= 60 {
                    (m, h) = (0, (h + 1) % 24);
                }
                // Drop-frame skips frames 0 and 1 each minute, except every tenth.
                if drop_frame && m % 10 != 0 {
                    f = 2;
                }
            }
        }
    }
    let half_bit = sample_rate / (fps * 160.0);
    let n = super::round(levels.len() as f64 * half_bit) as usize;
    (0..n).map(|i| (amplitude * levels[((i as f64 / half_bit) as usize).min(levels.len() - 1)]) as f32).collect()
}

/// The running timecode, carried forward between decoded frames. All times in seconds of the same clock.
#[derive(Clone, Copy, Debug, Default)]
pub struct Clock {
    last: Option<(Frame, f64)>,
}

impl Clock {
    pub fn got(&mut self, frame: Frame, now: f64) {
        self.last = Some((frame, now));
    }

    pub fn read(&self, now: f64) -> model::Timecode {
        let Some((frame, at)) = self.last else { return model::Timecode { running: false, time: 0.0 } };
        let age = now - at;
        let running = age < 0.3;
        // a frame is reported when it has ended, so the position is one frame further on
        model::Timecode { running, time: frame.time + 1.0 / frame.fps + if running { age } else { 0.0 } }
    }

}

#[cfg(test)]
mod tests {
    use super::super::Rng;
    use super::*;

    const START: (u32, u32, u32, u32) = (1, 23, 45, 6);

    fn tc(f: &Frame) -> String {
        format!("{:02}:{:02}:{:02}:{:02}", f.h, f.m, f.s, f.f)
    }
    fn tcs(f: &[Frame]) -> Vec<String> {
        f.iter().map(tc).collect()
    }
    /// Non-drop timecode `n` frames after `start`.
    fn after((h, m, s, f): (u32, u32, u32, u32), n: u32, fps: u32) -> String {
        let total = ((h * 60 + m) * 60 + s) * fps + f + n;
        format!("{:02}:{:02}:{:02}:{:02}", total / (3600 * fps) % 24, total / (60 * fps) % 60, total / fps % 60, total % fps)
    }
    /// What decoding `count` encoded frames yields: the first frame only supplies the sync word that frames the
    /// second, so it is never reported.
    fn sequence(count: u32, fps: u32) -> Vec<String> {
        (1..count).map(|i| after(START, i, fps)).collect()
    }
    fn make(count: usize, sr: f64, fps: f64) -> Vec<f32> {
        encode(START, count, sr, fps, 0.8, false)
    }
    fn decode(dec: &mut Decoder, audio: &[f32]) -> Vec<Frame> {
        audio.chunks(128).flat_map(|c| dec.push(c)).collect()
    }
    fn round_trip(sr: f64, fps: f64) {
        let mut dec = Decoder::new(sr, fps);
        let frames = dec.push(&make(40, sr, fps));
        assert_eq!(tcs(&frames), sequence(40, fps as u32));
        assert!(frames.iter().all(|f| !f.drop_frame && f.fps == fps));
        assert!(dec.fps == fps && dec.locked);
        let last = frames.last().unwrap();
        assert!((last.time - (f64::from(last.h * 3600 + last.m * 60 + last.s) + f64::from(last.f) / fps)).abs() < 1e-9);
    }
    fn round_trip_drop_frame(sr: f64) {
        let mut dec = Decoder::new(sr, 29.97);
        let frames = dec.push(&encode((0, 0, 59, 26), 7, sr, 29.97, 0.8, true));
        assert_eq!(tcs(&frames), ["00:00:59:27", "00:00:59:28", "00:00:59:29", "00:01:00:02", "00:01:00:03", "00:01:00:04"]);
        assert!(frames.iter().all(|f| f.drop_frame) && dec.fps == 29.97);
        // No frames are dropped at every tenth minute.
        let tenth = Decoder::new(sr, 29.97).push(&encode((0, 9, 59, 28), 4, sr, 29.97, 0.8, true));
        assert_eq!(tcs(&tenth), ["00:09:59:29", "00:10:00:00", "00:10:00:01"]);
    }

    #[test]
    fn round_trip_24_fps_at_44100() {
        round_trip(44100.0, 24.0);
    }
    #[test]
    fn round_trip_25_fps_at_44100() {
        round_trip(44100.0, 25.0);
    }
    #[test]
    fn round_trip_30_fps_at_44100() {
        round_trip(44100.0, 30.0);
    }
    #[test]
    fn round_trip_drop_frame_at_44100() {
        round_trip_drop_frame(44100.0);
    }
    #[test]
    fn round_trip_24_fps_at_48000() {
        round_trip(48000.0, 24.0);
    }
    #[test]
    fn round_trip_25_fps_at_48000() {
        round_trip(48000.0, 25.0);
    }
    #[test]
    fn round_trip_30_fps_at_48000() {
        round_trip(48000.0, 30.0);
    }
    #[test]
    fn round_trip_drop_frame_at_48000() {
        round_trip_drop_frame(48000.0);
    }

    #[test]
    fn pushes_of_128_samples() {
        assert_eq!(tcs(&decode(&mut Decoder::new(48000.0, 25.0), &make(50, 48000.0, 25.0))), sequence(50, 25));
    }

    #[test]
    fn low_level_signal() {
        let audio = encode(START, 30, 44100.0, 25.0, 0.05, false);
        assert!(audio.iter().all(|x| *x < 0.051));
        assert_eq!(tcs(&decode(&mut Decoder::new(44100.0, 25.0), &audio)), sequence(30, 25));
    }

    #[test]
    fn a_level_drop_mid_stream_relocks() {
        let mut audio = encode(START, 25, 48000.0, 25.0, 1.0, false);
        audio.extend(encode((1, 23, 46, 6), 25, 48000.0, 25.0, 0.05, false));
        let frames = tcs(&decode(&mut Decoder::new(48000.0, 25.0), &audio));
        assert_eq!(frames[..24], sequence(25, 25));
        assert!(frames.len() >= 40);
        assert_eq!(*frames.last().unwrap(), after(START, 49, 25));
    }

    #[test]
    fn inverted_polarity() {
        let audio: Vec<f32> = make(30, 48000.0, 30.0).iter().map(|x| -x).collect();
        assert_eq!(tcs(&decode(&mut Decoder::new(48000.0, 30.0), &audio)), sequence(30, 30));
    }

    #[test]
    fn dc_offset() {
        for amplitude in [0.8, 0.05] {
            let audio: Vec<f32> = encode(START, 30, 48000.0, 25.0, amplitude, false).iter().map(|x| x + 0.2).collect();
            assert_eq!(tcs(&decode(&mut Decoder::new(48000.0, 25.0), &audio)), sequence(30, 25));
        }
    }

    #[test]
    fn white_noise_at_minus_30_db() {
        for sr in [44100.0, 48000.0] {
            let mut r = Rng(1);
            let rms = 10f64.powf(-30.0 / 20.0);
            let mut noise = || rms * (-2.0 * (1.0 - r.next()).ln()).sqrt() * (2.0 * std::f64::consts::PI * r.next()).cos();
            let audio: Vec<f32> = make(100, sr, 30.0).iter().map(|x| x + noise() as f32).collect();
            assert_eq!(tcs(&decode(&mut Decoder::new(sr, 30.0), &audio)), sequence(100, 30));
        }
    }

    #[test]
    fn rolls_over_the_hour_and_midnight() {
        let frames = Decoder::new(48000.0, 25.0).push(&encode((0, 59, 59, 22), 5, 48000.0, 25.0, 0.8, false));
        assert_eq!(tcs(&frames), ["00:59:59:23", "00:59:59:24", "01:00:00:00", "01:00:00:01"]);
        assert_eq!((frames[2].time, frames[1].time), (3600.0, 3599.0 + 24.0 / 25.0));
        let day = Decoder::new(48000.0, 25.0).push(&encode((23, 59, 59, 23), 3, 48000.0, 25.0, 0.8, false));
        assert_eq!(tcs(&day), ["23:59:59:24", "00:00:00:00"]);
    }

    #[test]
    fn locks_after_two_frames_and_unlocks_after_half_a_second_of_silence() {
        let mut dec = Decoder::new(48000.0, 25.0);
        assert!(!dec.locked);
        let audio = make(6, 48000.0, 25.0);
        let n = 48000 / 25;
        assert_eq!(dec.push(&audio[..n]).len(), 0);
        assert_eq!(dec.push(&audio[n..2 * n]).len(), 1);
        assert!(!dec.locked);
        assert_eq!(dec.push(&audio[2 * n..3 * n]).len(), 1);
        assert!(dec.locked);
        dec.push(&audio[3 * n..]);
        assert!(dec.locked);
        assert!(decode(&mut dec, &vec![0.0; 128 * 150]).is_empty()); // 0.4 s
        assert!(dec.locked);
        decode(&mut dec, &vec![0.0; 128 * 75]); // 0.2 s more
        assert!(!dec.locked);
        // And it locks again when the signal returns.
        let again = decode(&mut dec, &make(5, 48000.0, 25.0));
        assert!(again.len() >= 3 && dec.locked);
        assert_eq!(tc(again.last().unwrap()), after(START, 4, 25));
    }

    #[test]
    fn detects_the_frame_rate_when_it_differs_from_the_configured_one() {
        for sr in [44100.0, 48000.0] {
            for (given, actual) in [(25.0, 30.0), (25.0, 24.0), (30.0, 24.0), (24.0, 30.0), (30.0, 25.0)] {
                let mut dec = Decoder::new(sr, given);
                let frames = decode(&mut dec, &make(60, sr, actual));
                assert_eq!(dec.fps, actual, "{given} -> {actual} at {sr}");
                assert!(frames.len() >= 55 && dec.locked, "{given} -> {actual} at {sr}: {} frames", frames.len());
                assert_eq!(tcs(&frames), sequence(60, actual as u32)[59 - frames.len()..]);
            }
            let mut dec = Decoder::new(sr, 25.0);
            decode(&mut dec, &encode(START, 60, sr, 29.97, 0.8, true));
            assert_eq!(dec.fps, 29.97);
            // 29.97 non-drop is told apart from 30 by the frame duration.
            let mut dec = Decoder::new(sr, 30.0);
            decode(&mut dec, &make(60, sr, 29.97));
            assert_eq!(dec.fps, 29.97);
        }
    }

    #[test]
    fn ten_percent_faster_or_slower_stays_readable() {
        for fps in [24.0, 25.0, 30.0] {
            for speed in [0.9, 1.1] {
                // Encoding for a slower clock and playing at 48 kHz speeds the signal up.
                let audio = make(60, 48000.0 / speed, fps);
                for given in [fps, 25.0] {
                    let mut dec = Decoder::new(48000.0, given);
                    let frames = decode(&mut dec, &audio);
                    assert!(frames.len() >= 55 && dec.locked, "{fps} fps x{speed} (decoder {given}): {} frames", frames.len());
                    assert_eq!(tcs(&frames), sequence(60, fps as u32)[59 - frames.len()..]);
                }
            }
        }
    }

    #[test]
    fn the_clock_runs_on_between_frames_and_stops_without_a_signal() {
        let mut c = Clock::default();
        assert!(!c.read(5.0).running);
        for f in decode(&mut Decoder::new(48000.0, 25.0), &make(10, 48000.0, 25.0)) {
            c.got(f, 100.0);
        }
        let at = f64::from(1 * 3600 + 23 * 60 + 45) + 16.0 / 25.0;
        let r = c.read(100.1);
        assert!(r.running && (r.time - (at + 0.1)).abs() < 1e-9);
        let r = c.read(101.0);
        assert!(!r.running && (r.time - at).abs() < 1e-9);
    }
}
