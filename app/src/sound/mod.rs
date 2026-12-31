//! The sound of the show. The engine says for every frame what should be heard and where in its file each sound is
//! (`Desk`); the sound card's own thread plays it (`Player`), and keeps to the engine's playheads: the picture leads.
mod device;
mod fx;
pub mod tap;
pub mod track;

pub use device::start;

use crate::engine::media::VideoInfo;
use crate::rules::anim::Levels;
use crate::rules::model::{self as M, Sounding};
use crate::rules::types::{AudioEffect, Clip, Comp};
use fx::Fx;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use track::{Track, RATE};

/// Further off than this is a jump (seconds); up to it a sound catches up without being noticed.
const JUMP: f64 = 0.05;
/// Catching up starts when a sound is this far off, and ends when it is this close.
const DRIFT: (f64, f64) = (0.012, 0.002);
/// Of its speed, at the most: three hundredths of a semitone.
const HURRY: f64 = 0.002;
/// Frames in which one sound gives way to another, so nothing clicks.
const FADE: u32 = 240;
/// How long an effect goes on after its clip has stopped.
const TAIL: Duration = Duration::from_secs(5);
/// Unpacked sound that is kept for clips that aren't playing.
const KEEP: usize = 512 << 20;
/// Frames that are looked at to see how loud the low, middle and high notes are.
const LOOK: usize = 1024;

/// What the engine and the sound card tell each other. The card's thread never waits for a lock.
#[derive(Default)]
pub struct Link {
    /// The newest wishes, until the card takes them.
    next: Mutex<Option<Box<Mix>>>,
    /// Used up; thrown away by the engine, which has the time for it.
    done: Mutex<Option<Box<Mix>>>,
    /// What was heard last, both sides together.
    heard: Heard,
    pub stats: Mutex<Stats>,
    /// For a recording.
    pub tap: Arc<tap::Tap>,
}

struct Heard {
    ring: Vec<AtomicU32>,
    at: AtomicUsize,
}

impl Default for Heard {
    fn default() -> Self {
        Heard { ring: (0..LOOK).map(|_| AtomicU32::new(0)).collect(), at: AtomicUsize::new(0) }
    }
}

/// How well the sound keeps to the playheads, in seconds.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub blocks: u64,
    pub sum: f64,
    pub longest: f64,
    pub jumps: u64,
}

struct Mix {
    /// The moment the places below are for.
    when: Instant,
    voices: Vec<Now>,
    fx: Chain,
}

type Chain = Vec<(Arc<Mutex<Fx>>, [f32; 3])>;

/// One sound, now.
struct Now {
    head: Arc<Mutex<Head>>,
    track: Arc<Track>,
    /// Seconds into the file; none when it just runs on.
    at: Option<f64>,
    /// Seconds of the file a second; negative backwards.
    speed: f64,
    /// Where it goes round without a gap (seconds).
    lap: Option<(f64, f64)>,
    gain: f32,
    pan: f32,
    fx: Chain,
}

/// Where the card is in a sound.
#[derive(Default)]
struct Head {
    /// In frames of the file; none before the first sound of it.
    pos: Option<f64>,
    gain: f32,
    /// Seconds behind the playhead, evened out.
    behind: f64,
    hurry: bool,
    speed: f64,
    /// The place it jumped away from, and how many frames of that are still to be heard.
    old: Option<(f64, u32)>,
}

// ---------- the engine's side ----------
struct Voice {
    head: Arc<Mutex<Head>>,
    fx: HashMap<String, (String, Arc<Mutex<Fx>>)>,
    path: String,
    chain: Vec<AudioEffect>,
    pan: f64,
    speed: f64,
    /// When it was last wanted.
    used: Instant,
}

pub struct Desk {
    link: Arc<Link>,
    ffmpeg: Option<PathBuf>,
    tracks: HashMap<String, (Arc<Track>, Instant)>,
    voices: HashMap<String, Voice>,
    fx: HashMap<String, (String, Arc<Mutex<Fx>>)>,
    bins: Vec<f64>,
}

/// The effects that are on, built where they are new.
fn chain(have: &mut HashMap<String, (String, Arc<Mutex<Fx>>)>, list: &[AudioEffect]) -> Chain {
    have.retain(|id, (kind, _)| list.iter().any(|e| e.id == *id && e.kind == *kind && !e.bypass));
    let on = list.iter().filter(|e| !e.bypass).filter_map(|e| {
        if !have.contains_key(&e.id) {
            have.insert(e.id.clone(), (e.kind.clone(), Arc::new(Mutex::new(Fx::new(&e.kind)?))));
        }
        let first = crate::rules::constants::audio_effect(&e.kind).unwrap_or_default();
        let v = std::array::from_fn(|i| e.values.get(i).copied().or(first.get(i).map(|p| p.1)).unwrap_or(0.0) as f32);
        Some((have[&e.id].1.clone(), v))
    });
    on.collect()
}

impl Desk {
    pub fn new(link: Arc<Link>, ffmpeg: Option<PathBuf>) -> Desk {
        Desk { link, ffmpeg, tracks: HashMap::new(), voices: HashMap::new(), fx: HashMap::new(), bins: vec![0.0; LOOK / 2] }
    }

    /// Say what is to be heard now.
    pub fn play(&mut self, comp: &Comp, rt: &M::Runtime, files: &HashMap<String, Option<VideoInfo>>, on: bool, when: Instant) {
        drop(self.link.done.lock().unwrap().take());
        let mut voices = Vec::new();
        for (li, state) in rt.layers.iter().enumerate().filter(|(li, _)| on && *li < comp.layers.len() && M::layer_on(comp, *li)) {
            let lay = &comp.layers[li];
            let loud = lay.volume * lay.master * comp.volume * M::group_of(comp, li).map_or(1.0, |g| g.master * g.volume);
            let playing = state.playing.as_ref().and_then(|p| Some((M::play_clip(comp, p)?, p, 1.0, true)));
            let leaving = state.leaving.as_ref().and_then(|l| Some((M::play_clip(comp, &l.play)?, &l.play, 1.0 - l.progress, false))).filter(|l| playing.as_ref().is_none_or(|p| p.0.id != l.0.id));
            for (clip, p, part, leads) in playing.into_iter().chain(leaving) {
                let length = files.get(clip.source.str("path")).and_then(|f| f.as_ref()).map(|f| f.duration);
                let s = M::sounding(clip, comp, rt, li, p, length);
                let own = clip.source.is(&["video", "audio"]) && !(clip.source.is(&["video"]) && clip.audio.muted);
                let paths = [own.then(|| clip.source.str("path")), clip.audio.path.as_deref()];
                for (i, path) in paths.into_iter().enumerate().filter_map(|(i, p)| Some((i, p.filter(|p| !p.is_empty())?))) {
                    let gain = (loud * clip.volume * part).clamp(0.0, 1.0);
                    voices.extend(self.voice(&format!("{li}:{}:{i}", clip.id), clip, path, &s, gain as f32, leads, when));
                }
            }
        }
        // what has stopped fades out, and its effects die away
        for v in self.voices.values_mut().filter(|v| v.used != when) {
            let Some((track, _)) = self.tracks.get(&v.path) else { continue };
            let fx = chain(&mut v.fx, &v.chain);
            voices.push(Now { head: v.head.clone(), track: track.clone(), at: None, speed: v.speed, lap: None, gain: 0.0, pan: v.pan as f32, fx });
        }
        self.voices.retain(|_, v| when.duration_since(v.used) < if v.fx.is_empty() { TAIL / 20 } else { TAIL });
        let fx = chain(&mut self.fx, &comp.audio_effects);
        *self.link.next.lock().unwrap() = Some(Box::new(Mix { when, voices, fx }));
        self.forget();
    }

    /// Unpack the sounds of a clip that is about to start.
    pub fn ready(&mut self, clip: &Clip, when: Instant) {
        let own = clip.source.is(&["audio"]) || (clip.source.is(&["video"]) && !clip.audio.muted);
        for path in [own.then(|| clip.source.str("path")), clip.audio.path.as_deref()].into_iter().flatten().filter(|p| !p.is_empty()) {
            self.track(path, when);
        }
    }

    fn track(&mut self, path: &str, when: Instant) -> Option<Arc<Track>> {
        if !self.tracks.contains_key(path) {
            self.tracks.insert(path.into(), (Track::open(self.ffmpeg.clone()?, path), when));
        }
        let (track, used) = self.tracks.get_mut(path)?;
        *used = when;
        Some(track.clone())
    }

    #[allow(clippy::too_many_arguments)]
    fn voice(&mut self, key: &str, clip: &Clip, path: &str, s: &Sounding, gain: f32, leads: bool, when: Instant) -> Option<Now> {
        let track = self.track(path, when)?;
        if self.voices.get(key).is_some_and(|v| v.path != path) {
            self.voices.remove(key);
        }
        let v = self.voices.entry(key.into()).or_insert_with(|| Voice { head: Default::default(), fx: HashMap::new(), path: path.into(), chain: vec![], pan: 0.0, speed: 0.0, used: when });
        (v.used, v.pan, v.speed) = (when, clip.audio.pan.clamp(-1.0, 1.0), s.speed);
        if v.chain != clip.audio_effects {
            v.chain.clone_from(&clip.audio_effects);
        }
        let fx = chain(&mut v.fx, &clip.audio_effects);
        // the playhead of a clip that is being left stands still; its sound runs on while it fades
        Some(Now { head: v.head.clone(), track, at: leads.then_some(s.at), speed: s.speed, lap: s.lap, gain: if s.speed == 0.0 { 0.0 } else { gain }, pan: v.pan as f32, fx })
    }

    /// Let go of the sounds that weren't needed for longest, when there are too many.
    fn forget(&mut self) {
        let mut all: usize = self.tracks.values().map(|t| t.0.bytes()).sum();
        while all > KEEP {
            let idle = self.tracks.iter().filter(|(path, _)| self.voices.values().all(|v| v.path != **path)).min_by_key(|(_, t)| t.1).map(|(p, _)| p.clone());
            let Some((track, _)) = idle.and_then(|p| self.tracks.remove(&p)) else { break };
            all -= track.bytes();
        }
    }

    /// The exact length of a sound file, once it is known.
    pub fn length(&self, path: &str) -> Option<f64> {
        self.tracks.get(path)?.0.seconds().filter(|s| *s > 0.0)
    }

    /// The file is to be read anew.
    pub fn reload(&mut self, path: &str) {
        self.tracks.remove(path);
    }

    /// How loud the low, middle and high notes are now, 0..1: the same measure as 0.4.1 (a web browser's analyser).
    pub fn levels(&mut self) -> Levels {
        let h = &self.link.heard;
        let from = h.at.load(Acquire);
        let mut re: Vec<f64> = (0..LOOK).map(|i| f64::from(f32::from_bits(h.ring[(from + i) % LOOK].load(Relaxed)))).collect();
        for (i, v) in re.iter_mut().enumerate() {
            let x = std::f64::consts::TAU * i as f64 / LOOK as f64;
            *v *= 0.42 - 0.5 * x.cos() + 0.08 * (2.0 * x).cos();
        }
        let mut im = vec![0.0; LOOK];
        fourier(&mut re, &mut im);
        let bytes: Vec<u8> = self.bins.iter_mut().zip(re.iter().zip(&im)).map(|(bin, (re, im))| {
            *bin = *bin * 0.6 + re.hypot(*im) / LOOK as f64 * 0.4;
            // -100 dB is nothing, -30 dB is full
            ((20.0 * bin.log10() + 100.0) * 255.0 / 70.0).clamp(0.0, 255.0) as u8
        }).collect();
        Levels::from_spectrum(&bytes)
    }
}

/// Which notes there are in a piece of sound (fast Fourier transform, in place; the length is a power of two).
fn fourier(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if j > i {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        for k in 0..len / 2 {
            let (s, c) = (-std::f64::consts::TAU * k as f64 / len as f64).sin_cos();
            for a in (k..n).step_by(len) {
                let b = a + len / 2;
                let (x, y) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                (re[a], im[a]) = (re[a] + x, im[a] + y);
            }
        }
        len *= 2;
    }
}

// ---------- the sound card's side ----------
pub struct Player {
    link: Arc<Link>,
    mix: Option<Box<Mix>>,
    one: Vec<[f32; 2]>,
    all: Vec<[f32; 2]>,
}

/// Frames worked out at a time.
const BLOCK: usize = 256;

impl Player {
    pub fn new(link: Arc<Link>) -> Player {
        Player { link, mix: None, one: vec![[0.0; 2]; BLOCK], all: vec![[0.0; 2]; BLOCK] }
    }

    /// The next frames, the first of which is heard at `at`; `rate`: frames a second.
    pub fn play(&mut self, out: &mut dyn FnMut([f32; 2]), frames: usize, at: Instant, rate: f64) {
        if let (Ok(mut next), Ok(mut done)) = (self.link.next.try_lock(), self.link.done.try_lock()) {
            // the last one has been thrown away: there is room for this one
            if next.is_some() && done.is_none() {
                *done = std::mem::replace(&mut self.mix, next.take());
            }
        }
        let mut stats = Stats::default();
        let mut tap = self.link.tap.part(frames, at, rate);
        let mut from = 0;
        while from < frames {
            let n = BLOCK.min(frames - from);
            let all = &mut self.all[..n];
            all.fill([0.0; 2]);
            if let Some(mix) = &self.mix {
                let at = at + Duration::from_secs_f64(from as f64 / rate);
                let since = at.checked_duration_since(mix.when).map_or_else(|| -mix.when.duration_since(at).as_secs_f64(), |d| d.as_secs_f64());
                for v in &mix.voices {
                    let one = &mut self.one[..n];
                    v.play(one, since, rate, &mut stats);
                    for (fx, values) in &v.fx {
                        if let Ok(mut fx) = fx.try_lock() {
                            fx.run(one, *values, rate);
                        }
                    }
                    pan(one, v.pan);
                    all.iter_mut().zip(one).for_each(|(a, o)| *a = [a[0] + o[0], a[1] + o[1]]);
                }
                for (fx, values) in &mix.fx {
                    if let Ok(mut fx) = fx.try_lock() {
                        fx.run(all, *values, rate);
                    }
                }
            }
            let heard = &self.link.heard;
            let mut k = heard.at.load(Relaxed);
            for f in all {
                heard.ring[k].store(((f[0] + f[1]) / 2.0).to_bits(), Relaxed);
                k = (k + 1) % LOOK;
                let f = f.map(|v| v.clamp(-1.0, 1.0));
                out(f);
                if let Some(t) = &mut tap {
                    t.push(f);
                }
            }
            heard.at.store(k, Release);
            from += n;
        }
        if let Some(t) = tap {
            t.done();
        }
        if let Ok(mut s) = self.link.stats.try_lock() {
            *s = Stats { blocks: s.blocks + stats.blocks, sum: s.sum + stats.sum, longest: s.longest.max(stats.longest), jumps: s.jumps + stats.jumps };
        }
    }
}

/// Equal power, for a sound that has two sides already (as in a web browser).
fn pan(s: &mut [[f32; 2]], p: f32) {
    if p == 0.0 {
        return;
    }
    let (right, left) = ((if p < 0.0 { p + 1.0 } else { p }) * std::f32::consts::FRAC_PI_2).sin_cos();
    for f in s {
        *f = if p < 0.0 { [f[0] + f[1] * left, f[1] * right] } else { [f[0] * left, f[1] + f[0] * right] };
    }
}

impl Now {
    /// `since`: seconds from the moment the wishes are for until the first frame is heard.
    fn play(&self, out: &mut [[f32; 2]], since: f64, rate: f64, stats: &mut Stats) {
        out.fill([0.0; 2]);
        let Ok(mut head) = self.head.try_lock() else { return };
        let h = &mut *head;
        let lap = self.lap.map(|(a, b)| (a * RATE, b * RATE)).filter(|(a, b)| b - a > f64::from(FADE));
        let into = |p: f64| lap.map_or(p, |(a, b)| if p < a || p >= b { a + (p - a).rem_euclid(b - a) } else { p });
        let want = self.at.map(|at| into((at + self.speed * since) * RATE));
        let pos = match (h.pos, want) {
            (Some(p), _) => p,
            (None, Some(w)) => {
                // nothing to hear yet: start when the first part of the file is there
                if self.track.frames() as f64 <= w && self.track.reading() {
                    return;
                }
                h.speed = self.speed;
                w.round()
            }
            (None, None) => return,
        };
        let mut pos = pos;
        let mut push = 0.0;
        if let Some(want) = want.filter(|_| self.speed != 0.0) {
            let mut behind = want - pos;
            if let Some((a, b)) = lap {
                // the short way round
                behind = (behind + (b - a) / 2.0).rem_euclid(b - a) - (b - a) / 2.0;
            }
            let behind = behind / RATE;
            if behind.abs() > JUMP || (h.speed < 0.0) != (self.speed < 0.0) {
                h.old = Some((pos, FADE));
                pos = want.round();
                (h.behind, h.hurry) = (0.0, false);
                stats.jumps += 1;
            } else {
                let part = (out.len() as f64 / rate / 0.5).min(1.0);
                h.behind += (behind - h.behind) * part;
                h.hurry = h.behind.abs() > if h.hurry { DRIFT.1 } else { DRIFT.0 };
                if h.hurry {
                    push = (h.behind * 0.2).clamp(-HURRY, HURRY);
                }
                if self.gain > 0.0 {
                    stats.blocks += 1;
                    stats.sum += behind.abs();
                    stats.longest = stats.longest.max(behind.abs());
                }
            }
            h.speed = self.speed;
        }
        let step = (self.speed + push) * RATE / rate;
        for f in out {
            h.gain += (self.gain - h.gain).clamp(-1.0 / FADE as f32, 1.0 / FADE as f32);
            if h.gain > 0.0 {
                let mut v = self.track.at(pos);
                if let Some((old, left)) = &mut h.old {
                    let (k, o) = (*left as f32 / FADE as f32, self.track.at(*old));
                    v = [0, 1].map(|c| v[c] + (o[c] - v[c]) * k);
                    *old += step;
                    *left -= 1;
                }
                *f = v.map(|v| v * h.gain);
            }
            h.old = h.old.filter(|o| o.1 > 0);
            pos = into(pos + step);
        }
        h.pos = Some(pos);
    }
}

#[cfg(test)]
mod tests;
