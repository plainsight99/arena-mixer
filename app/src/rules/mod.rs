//! The rules of the mixer: what a show is made of, how it moves forward in time, and what keys, MIDI, DMX and
//! OSC do to it. No drawing and no windows in here, so all of it runs in tests.
pub mod anim;
pub mod constants;
pub mod dmx;
pub mod envelope;
pub mod ltc;
pub mod model;
pub mod oscmap;
pub mod output;
pub mod resolume;
pub mod schedule;
pub mod settings;
pub mod shortcuts;
pub mod text;
pub mod types;
pub mod xml;

#[cfg(test)]
mod replay;

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

fn base36(mut n: u64) -> String {
    let mut out = Vec::new();
    loop {
        out.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize]);
        n /= 36;
        if n == 0 {
            break;
        }
    }
    out.reverse();
    String::from_utf8(out).unwrap()
}

/// A new id for a clip, layer, effect, ...: the time and a running number.
pub fn uid() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    base36(ms) + &base36(NEXT.fetch_add(1, Ordering::Relaxed))
}

/// Random numbers for transitions, random play modes and Auto Pilot (mulberry32).
#[derive(Clone, Debug)]
pub struct Rng(pub u32);

impl Rng {
    pub fn from_time() -> Self {
        Rng(SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u32))
    }

    /// The next number, 0 up to but not including 1.
    pub fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        mix(self.0)
    }

    /// A random index below `len`.
    pub fn below(&mut self, len: usize) -> usize {
        (self.next() * len as f64) as usize
    }
}

fn mix(seed: u32) -> f64 {
    let mut t = (seed ^ (seed >> 15)).wrapping_mul(1 | seed);
    t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
    f64::from(t ^ (t >> 14)) / 4_294_967_296.0
}

/// Rounds halves up (also below zero), as the values in saved files and on MIDI outputs always were.
pub fn round(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// Do the parts of `text` (split at ':' or '/') fit `pattern`, where `#` stands for a whole number? Gives the numbers.
pub fn fits(pattern: &str, text: &str, split: char) -> Option<Vec<usize>> {
    let (mut p, mut t) = (pattern.split(split), text.split(split));
    let mut numbers = Vec::new();
    loop {
        match (p.next(), t.next()) {
            (None, None) => return Some(numbers),
            (Some(a), Some(b)) => match a.split_once('#') {
                Some((before, _)) => numbers.push(digits(b.strip_prefix(before)?)?),
                None if a == b => {}
                None => return None,
            },
            _ => return None,
        }
    }
}

/// A whole number written with digits only.
pub fn digits(s: &str) -> Option<usize> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}
