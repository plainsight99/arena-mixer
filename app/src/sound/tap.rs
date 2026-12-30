//! The sound of the mix for a recording, as it goes to the sound card. The card's thread writes and never waits;
//! what doesn't fit is left out.
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::time::{Duration, Instant};

/// Room for five seconds at 48000 frames a second.
const ROOM: usize = 1 << 18;

pub struct Tap {
    on: AtomicBool,
    /// Frames a second of the sound card; 0 before it played anything.
    rate: AtomicU32,
    began: Instant,
    /// For every part: the number of frames with their rate, the moment the first is heard, and the frames.
    ring: Box<[AtomicU64]>,
    written: AtomicUsize,
    read: AtomicUsize,
}

impl Default for Tap {
    fn default() -> Self {
        Tap { on: AtomicBool::new(false), rate: AtomicU32::new(0), began: Instant::now(), ring: (0..ROOM).map(|_| AtomicU64::new(0)).collect(), written: AtomicUsize::new(0), read: AtomicUsize::new(0) }
    }
}

/// A part being written.
pub struct Part<'a> {
    tap: &'a Tap,
    at: usize,
}

/// Some sound, and when it is heard.
pub struct Sound {
    pub at: Instant,
    pub rate: f64,
    pub frames: Vec<[f32; 2]>,
}

impl Tap {
    pub(super) fn part(&self, frames: usize, at: Instant, rate: f64) -> Option<Part<'_>> {
        self.rate.store(rate as u32, Relaxed);
        let from = self.written.load(Relaxed);
        if !self.on.load(Acquire) || frames == 0 || from.wrapping_sub(self.read.load(Acquire)) + frames + 2 > ROOM {
            return None;
        }
        let mut p = Part { tap: self, at: from };
        p.word((frames as u64) << 32 | rate as u64);
        p.word(at.saturating_duration_since(self.began).as_nanos() as u64);
        Some(p)
    }

    /// Listen from now on. There is one listener at a time.
    pub fn listen(&self) {
        self.read.store(self.written.load(Acquire), Release);
        self.on.store(true, Release);
    }

    pub fn stop(&self) {
        self.on.store(false, Release);
    }

    /// Frames a second that the recording is made with.
    pub fn rate(&self) -> u32 {
        Some(self.rate.load(Relaxed)).filter(|r| *r > 0).unwrap_or(48000)
    }

    /// The next part, when there is one.
    pub fn next(&self) -> Option<Sound> {
        let from = self.read.load(Relaxed);
        if from == self.written.load(Acquire) {
            return None;
        }
        let word = |i: usize| self.ring[from.wrapping_add(i) % ROOM].load(Relaxed);
        let (head, at) = (word(0), word(1));
        let n = (head >> 32) as usize;
        let frames = (0..n).map(|i| word(i + 2)).map(|w| [f32::from_bits((w >> 32) as u32), f32::from_bits(w as u32)]).collect();
        self.read.store(from.wrapping_add(n + 2), Release);
        Some(Sound { at: self.began + Duration::from_nanos(at), rate: (head & 0xFFFF_FFFF) as f64, frames })
    }
}

impl Part<'_> {
    fn word(&mut self, w: u64) {
        self.tap.ring[self.at % ROOM].store(w, Relaxed);
        self.at = self.at.wrapping_add(1);
    }

    pub(super) fn push(&mut self, f: [f32; 2]) {
        self.word(u64::from(f[0].to_bits()) << 32 | u64::from(f[1].to_bits()));
    }

    pub(super) fn done(self) {
        self.tap.written.store(self.at, Release);
    }
}
