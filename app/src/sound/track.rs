//! The sound of a file, unpacked into memory by the ffmpeg that comes with the app. Playing can start as soon as the
//! first part is there, and jumping, looping and playing backwards are then only a matter of reading elsewhere.
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering::*};
use std::sync::{Arc, OnceLock, Weak};

/// Every track is unpacked at this rate.
pub const RATE: f64 = 48000.0;
/// Frames (left and right together) in a part: 0.7 s.
const PART: usize = 1 << 15;
/// Room for a little over three hours; what comes after that isn't heard.
const PARTS: usize = 1 << 14;

const READING: u8 = 0;
const DONE: u8 = 1;
const FAILED: u8 = 2;

pub struct Track {
    parts: Vec<OnceLock<Box<[i16]>>>,
    frames: AtomicUsize,
    state: AtomicU8,
}

impl Track {
    fn empty() -> Track {
        Track { parts: (0..PARTS).map(|_| OnceLock::new()).collect(), frames: AtomicUsize::new(0), state: AtomicU8::new(READING) }
    }

    /// Start unpacking a file. It stops by itself when nobody has the track any more.
    pub fn open(ffmpeg: PathBuf, path: &str) -> Arc<Track> {
        let track = Arc::new(Track::empty());
        let (to, path) = (Arc::downgrade(&track), path.to_string());
        let started = std::thread::Builder::new().name("sound file".into()).spawn(move || {
            let ok = unpack(&ffmpeg, &path, &to);
            if let Some(t) = to.upgrade() {
                t.state.store(if ok { DONE } else { FAILED }, Release);
            }
        });
        if started.is_err() {
            track.state.store(FAILED, Release);
        }
        track
    }

    /// Frames that can be heard so far.
    pub fn frames(&self) -> usize {
        self.frames.load(Acquire)
    }

    /// The length in seconds, once the whole file is there.
    pub fn seconds(&self) -> Option<f64> {
        (self.state.load(Acquire) == DONE).then(|| self.frames() as f64 / RATE)
    }

    pub fn reading(&self) -> bool {
        self.state.load(Acquire) == READING
    }

    pub fn bytes(&self) -> usize {
        self.frames() * 4
    }

    /// Left and right of one frame; silence outside the file. Never waits: the sound card asks for this.
    pub fn frame(&self, i: i64) -> [f32; 2] {
        let Ok(i) = usize::try_from(i) else { return [0.0; 2] };
        let Some(part) = self.parts.get(i / PART).and_then(OnceLock::get) else { return [0.0; 2] };
        let k = i % PART * 2;
        part.get(k..k + 2).map_or([0.0; 2], |s| [f32::from(s[0]) / 32768.0, f32::from(s[1]) / 32768.0])
    }

    /// Between two frames: a curve through the four around it. On a frame it is exactly that frame.
    pub fn at(&self, pos: f64) -> [f32; 2] {
        let (i, f) = (pos.floor() as i64, pos.fract().rem_euclid(1.0) as f32);
        let b = self.frame(i);
        if f == 0.0 {
            return b;
        }
        let (a, c, d) = (self.frame(i - 1), self.frame(i + 1), self.frame(i + 2));
        [0, 1].map(|k| {
            let (a, b, c, d) = (a[k], b[k], c[k], d[k]);
            b + 0.5 * f * (c - a + f * (2.0 * a - 5.0 * b + 4.0 * c - d + f * (3.0 * (b - c) + d - a)))
        })
    }

    fn put(&self, n: usize, part: Vec<i16>) {
        let frames = part.len() / 2;
        if self.parts[n].set(part.into()).is_ok() {
            self.frames.fetch_add(frames, Release);
        }
    }

    #[cfg(test)]
    pub fn made(frames: usize, f: impl Fn(usize) -> [f32; 2]) -> Arc<Track> {
        let t = Track::empty();
        for n in 0..frames.div_ceil(PART) {
            t.put(n, (n * PART..((n + 1) * PART).min(frames)).flat_map(|i| f(i).map(|v| (v * 32767.0).round() as i16)).collect());
        }
        t.state.store(DONE, Release);
        Arc::new(t)
    }
}

/// True when the file was read to its end. A file without sound gives an empty track.
fn unpack(ffmpeg: &Path, path: &str, to: &Weak<Track>) -> bool {
    // a sound that starts later than the picture gets silence in front, so both keep their places
    let args = ["-loglevel", "error", "-nostdin", "-i", path, "-vn", "-sn", "-dn", "-map", "0:a:0?", "-af", "aresample=async=1:first_pts=0", "-ac", "2", "-ar", "48000", "-f", "s16le", "-"];
    let Ok(mut child) = crate::helper(ffmpeg).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { return false };
    let mut out = child.stdout.take().expect("the output is piped");
    let mut whole = true;
    for n in 0..PARTS {
        let mut bytes = Vec::with_capacity(PART * 4);
        if (&mut out).take(PART as u64 * 4).read_to_end(&mut bytes).is_err() {
            whole = false;
        }
        let Some(track) = to.upgrade() else { break };
        let last = bytes.len() < PART * 4;
        if bytes.len() >= 4 {
            track.put(n, bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect::<Vec<_>>());
        }
        if last || !whole {
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    whole
}

/// How long a sound file is, in seconds.
pub fn length(ffmpeg: &Path, path: &str) -> Result<f64, String> {
    std::fs::File::open(path).map_err(|e| e.to_string())?;
    // asked for no output, ffmpeg describes the file and complains
    let out = crate::helper(ffmpeg).args(["-hide_banner", "-nostdin", "-i", path]).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stderr);
    if !text.lines().any(|l| l.trim_start().starts_with("Stream #") && l.contains("Audio:")) {
        return Err("there is no sound in this file".into());
    }
    described(&text).filter(|s| *s > 0.0).ok_or_else(|| "its length isn't known".into())
}

/// "  Duration: 00:03:25.12, start: ..."
fn described(text: &str) -> Option<f64> {
    let t = text.lines().find_map(|l| l.trim_start().strip_prefix("Duration: "))?.split(',').next()?;
    t.split(':').try_fold(0.0, |sum, v| Some(sum * 60.0 + v.trim().parse::<f64>().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_is_read_at_and_between_its_frames() {
        let t = Track::made(PART + 10, |i| [i as f32 / 40000.0, -(i as f32) / 40000.0]);
        assert_eq!((t.frames(), t.seconds()), (PART + 10, Some((PART + 10) as f64 / RATE)));
        assert_eq!(t.at(5.0), t.frame(5));
        // across the seam between two parts
        let v = t.at(PART as f64 - 0.5);
        assert!((v[0] - (PART as f32 - 0.5) / 40000.0).abs() < 1e-4 && (v[0] + v[1]).abs() < 1e-6, "{v:?}");
        assert_eq!((t.frame(-1), t.frame(PART as i64 + 10), t.at(1e12)), ([0.0; 2], [0.0; 2], [0.0; 2]));
    }

    #[test]
    fn the_length_is_read_from_the_description() {
        assert_eq!(described("Input #0, mp3\n  Duration: 01:03:25.12, start: 0.025057, bitrate: 320 kb/s"), Some(3805.12));
        assert_eq!(described("  Duration: N/A, bitrate: N/A"), None);
    }
}
