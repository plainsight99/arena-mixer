//! Video files the engine can't take apart itself (H.264, HEVC, ProRes, ...) are decoded by the ffmpeg that
//! ships with the app, running as a helper process that writes plain RGBA frames into a pipe. A reader
//! thread keeps a few frames ahead; when the file ends it starts again from the top, so a loop runs on
//! without a gap. Jumps and playing backwards mean starting the helper again at the new place, which takes
//! a moment: these formats are for playing forwards.
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct Piped {
    ffmpeg: PathBuf,
    path: String,
    pub width: u32,
    pub height: u32,
    fps: f64,
    frames: usize,
    rx: Receiver<(usize, Vec<u8>)>,
    stop: Arc<AtomicBool>,
    /// The frame last handed out.
    cur: Option<usize>,
    restarted: Instant,
}

fn spawn(ffmpeg: &PathBuf, path: &str, seconds: f64) -> std::io::Result<Child> {
    let mut c = crate::helper(ffmpeg);
    c.args(["-loglevel", "error", "-nostdin"]);
    // the Mac's own decoders where the format allows it; ffmpeg falls back to its own otherwise
    #[cfg(target_os = "macos")]
    c.args(["-hwaccel", "videotoolbox"]);
    c.args(["-ss", &format!("{seconds:.6}"), "-i", path, "-an", "-sn", "-f", "rawvideo", "-pix_fmt", "rgba", "-"]);
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
}

/// Read frames from the helper and hand them on, numbered; at the end of the file begin again at frame 0.
/// A second helper, already started at frame 0, waits for that moment (it stops by itself once its pipe is
/// full), so the loop comes round without the pause of starting one.
fn reader(ffmpeg: PathBuf, path: String, size: usize, fps: f64, frames: usize, start: usize, tx: SyncSender<(usize, Vec<u8>)>, stop: Arc<AtomicBool>) {
    let end = |c: &mut Child| {
        let _ = c.kill();
        let _ = c.wait();
    };
    let Ok(mut child) = spawn(&ffmpeg, &path, start as f64 / fps) else { return };
    let mut idx = start;
    let mut empty_runs = 0;
    while !stop.load(Ordering::Relaxed) && empty_runs < 2 {
        let mut next = spawn(&ffmpeg, &path, 0.0).ok();
        let finish = |child: &mut Child, next: &mut Option<Child>| {
            end(child);
            if let Some(n) = next {
                end(n);
            }
        };
        let Some(mut out) = child.stdout.take() else { return finish(&mut child, &mut next) };
        let mut got = 0usize;
        loop {
            let mut buf = vec![0u8; size];
            if out.read_exact(&mut buf).is_err() {
                break; // end of the file
            }
            got += 1;
            if tx.send((idx.min(frames.saturating_sub(1)), buf)).is_err() || stop.load(Ordering::Relaxed) {
                return finish(&mut child, &mut next);
            }
            idx += 1;
        }
        end(&mut child);
        empty_runs = if got == 0 { empty_runs + 1 } else { 0 };
        idx = 0;
        match next {
            Some(n) => child = n,
            None => return,
        }
    }
    end(&mut child);
}

impl Piped {
    pub fn open(ffmpeg: PathBuf, path: &str, width: u32, height: u32, fps: f64, frames: usize) -> Piped {
        let mut p = Piped { ffmpeg, path: path.to_string(), width, height, fps: if fps > 0.0 { fps } else { 30.0 }, frames: frames.max(1), rx: sync_channel(1).1, stop: Arc::new(AtomicBool::new(false)), cur: None, restarted: Instant::now() };
        p.start(0);
        p
    }

    fn start(&mut self, frame: usize) {
        self.stop.store(true, Ordering::Relaxed);
        self.stop = Arc::new(AtomicBool::new(false));
        // four frames ahead; the helper waits when that is full, so a paused clip costs nothing
        let (tx, rx) = sync_channel(4);
        self.rx = rx;
        self.cur = None;
        self.restarted = Instant::now();
        let (ffmpeg, path, size, fps, frames, stop) = (self.ffmpeg.clone(), self.path.clone(), self.width as usize * self.height as usize * 4, self.fps, self.frames, self.stop.clone());
        let _ = std::thread::Builder::new().name("video".into()).spawn(move || reader(ffmpeg, path, size, fps, frames, frame, tx, stop));
    }

    /// Whether the newest picture is the one for moment `t`.
    pub fn shows(&self, t: f64) -> bool {
        self.cur == Some(self.at(t))
    }

    fn at(&self, t: f64) -> usize {
        ((t.max(0.0) * self.fps) as usize).min(self.frames - 1)
    }

    /// The picture for moment `t` (seconds), if it is a new one and has arrived.
    pub fn frame_for(&mut self, t: f64) -> Option<Vec<u8>> {
        let n = self.frames;
        let want = self.at(t);
        if let Some(cur) = self.cur {
            let ahead = (want + n - cur) % n;
            if ahead == 0 {
                return None;
            }
            // further on than a moment's worth, or behind: a jump. Start the helper there (not too often).
            if ahead as f64 > self.fps * 0.75 {
                if self.restarted.elapsed() > Duration::from_millis(150) {
                    self.start(want);
                }
                return None;
            }
        }
        let mut got = None;
        while let Ok((idx, data)) = self.rx.try_recv() {
            self.cur = Some(idx);
            got = Some(data);
            let to_go = (want + n - idx) % n;
            if to_go == 0 || to_go > n / 2 {
                break; // there, or already past it
            }
        }
        got
    }
}

impl Drop for Piped {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::media::mov;

    fn frame_of(ffmpeg: &str, path: &str, n: usize) -> Vec<u8> {
        crate::helper(ffmpeg).args(["-loglevel", "error", "-i", path, "-vf", &format!("select=eq(n\\,{n})"), "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgba", "-"]).output().unwrap().stdout
    }
    fn differ(a: &[u8], b: &[u8]) -> f64 {
        a.iter().zip(b).map(|(x, y)| (*x as i32 - *y as i32).unsigned_abs() as u64).sum::<u64>() as f64 / a.len().max(1) as f64
    }

    /// ARENA_VIDEO_FILES="a.mp4:b.mov" ARENA_FFMPEG=/path/to/ffmpeg cargo test --release piped_plays -- --ignored --nocapture
    /// Plays each file for two seconds at its own speed, jumps, and runs over the end of the file.
    #[test]
    #[ignore = "needs video files: set ARENA_VIDEO_FILES"]
    fn piped_plays_in_step() {
        let files = std::env::var("ARENA_VIDEO_FILES").unwrap();
        let ffmpeg = std::env::var("ARENA_FFMPEG").expect("ARENA_FFMPEG");
        for path in files.split(':').filter(|p| !p.is_empty()) {
            let track = mov::video_track(&mut std::fs::File::open(path).unwrap()).unwrap();
            let (fps, n) = (track.fps(), track.samples.len());
            println!("{path}\n  {} {}x{} {n} frames {fps:.2} fps", track.codec_str(), track.width, track.height);
            let mut p = Piped::open(ffmpeg.clone().into(), path, track.width, track.height, fps, n);
            // forwards at the file's own speed, asked for 60 times a second like the engine does
            let start = Instant::now();
            let (mut shown, mut last, mut skipped, mut late) = (0, None, 0usize, 0.0f64);
            let mut first_at = None;
            while start.elapsed().as_secs_f64() < 2.0 {
                let t = start.elapsed().as_secs_f64();
                if p.frame_for(t).is_some() {
                    let cur = p.cur.unwrap();
                    first_at.get_or_insert(t);
                    if let Some(l) = last {
                        skipped += cur.saturating_sub(l + 1);
                    }
                    late = late.max(t - cur as f64 / fps);
                    last = Some(cur);
                    shown += 1;
                }
                std::thread::sleep(Duration::from_millis(16));
            }
            println!("  forwards 2 s: first picture after {:.0} ms, {shown} pictures shown, {skipped} skipped, furthest behind {:.0} ms", first_at.unwrap_or(9.9) * 1000.0, late * 1000.0);
            assert!(shown as f64 > fps * 1.5, "too few pictures arrived");
            // a jump: the picture that arrives is the one asked for
            let want = n / 2;
            let t = (want as f64 + 0.5) / fps;
            let a = Instant::now();
            let got = loop {
                if let Some(d) = p.frame_for(t) {
                    if p.cur == Some(want) {
                        break d;
                    }
                }
                assert!(a.elapsed() < Duration::from_secs(5), "the jump never arrived");
                std::thread::sleep(Duration::from_millis(5));
            };
            let d = differ(&got, &frame_of(&ffmpeg, path, want));
            println!("  jump to frame {want}: arrived after {:.0} ms, differs from that frame by {d:.3} (of 255)", a.elapsed().as_secs_f64() * 1000.0);
            assert!(d < 1.0, "the jump landed on another frame");
            // over the end of the file: the next pictures are the first ones again, without starting over
            let end = (n as f64 - 3.0) / fps;
            let a = Instant::now();
            while p.cur.is_none_or(|c| c + 4 < n) {
                p.frame_for(end);
                assert!(a.elapsed() < Duration::from_secs(5), "never reached the end");
                std::thread::sleep(Duration::from_millis(5));
            }
            let a = Instant::now();
            let mut wrapped = None;
            let mut k = 0usize;
            while wrapped.is_none() && a.elapsed() < Duration::from_secs(3) {
                // the engine's clock runs on past the end and wraps to the start
                let t = ((n - 3 + k / 2) % n) as f64 / fps;
                if p.frame_for(t + 0.5 / fps).is_some() && p.cur.is_some_and(|c| c < 10) {
                    wrapped = Some(a.elapsed());
                }
                k += 1;
                std::thread::sleep(Duration::from_millis(16));
            }
            println!("  over the end: first picture of the next round after {:.0} ms", wrapped.map(|d| d.as_secs_f64() * 1000.0).unwrap_or(-1.0));
            assert!(wrapped.is_some(), "the loop never came round");
        }
    }
}
